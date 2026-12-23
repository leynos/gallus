//! The supervisor body and panic guards for one supervised case run.
//!
//! Keeping the phase order in one place makes it clear that admission, lease,
//! measurement, verified cleanup, quarantine and outcome publication always
//! run for a held lease, even when a stage or cleanup panics.

use std::time::Instant;

use super::CaseRun;
use crate::{
    agent_browser::{AgentBrowserAdapter, Lease, execute, rows},
    case::{BatchOutcome, MeasurementFailure, MeasurementOutcome},
};

/// Runs one supervised case and returns the final outcome.
pub(super) fn supervise(adapter: &AgentBrowserAdapter, run: &CaseRun) -> MeasurementOutcome {
    let started = adapter.support.clock.now();
    if run.is_cancelled() {
        let outcome = rows::failure_outcome(MeasurementFailure::Cancelled {
            batch: BatchOutcome::Unobserved,
        });
        adapter.record_outcome_metrics(&outcome, started);
        return outcome;
    }
    let Some(admission) = adapter.support.admission.try_acquire() else {
        let outcome = *adapter.busy_outcome();
        adapter.record_outcome_metrics(&outcome, started);
        return outcome;
    };
    let (mut slot, generation) = match adapter.open_case() {
        Ok(opened) => opened,
        Err(outcome) => {
            adapter.record_outcome_metrics(&outcome, started);
            return *outcome;
        }
    };
    run.publish_generation(generation);
    if run.is_cancelled() {
        let outcome = rows::failure_outcome(MeasurementFailure::Cancelled {
            batch: BatchOutcome::Unobserved,
        });
        adapter.record_outcome_metrics(&outcome, started);
        return outcome;
    }
    let span = tracing::info_span!("agent_browser.case", adapter_id = adapter.id, generation);
    let _case_span = span.enter();
    let lease = match adapter.acquire_lease(generation) {
        Ok(lease) => lease,
        Err(outcome) => {
            adapter.record_outcome_metrics(&outcome, started);
            return *outcome;
        }
    };
    run.publish_evidence(lease.evidence(BatchOutcome::Unobserved));
    let request = run.shared.request.borrowed();
    let inputs = execute::StageInputs {
        lease: &lease,
        request: &request,
        started,
        run,
    };
    let execution = run_guarded(adapter, &inputs, run);
    let cleanup = cleanup_guarded(adapter, &lease, started, run);
    let outcome = rows::assemble(execution.measured, cleanup, &lease, execution.batch);
    adapter.record_quarantine(&mut slot, &outcome, generation);
    adapter.record_outcome_metrics(&outcome, started);
    drop(slot);
    drop(admission);
    outcome
}

/// Runs the measurement stages, converting a panic into a transport failure so
/// cleanup, quarantine and outcome publication still run for the held lease.
pub(super) fn run_guarded(
    adapter: &AgentBrowserAdapter,
    inputs: &execute::StageInputs<'_>,
    run: &CaseRun,
) -> execute::Execution {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        adapter.execute_stages(inputs)
    }))
    .unwrap_or_else(|payload| {
        let failure = MeasurementFailure::Transport(format!(
            "the case execution panicked: {}",
            panic_message(payload.as_ref())
        ));
        run.publish_failure(&failure);
        execute::Execution {
            batch: BatchOutcome::Unobserved,
            measured: Err(failure),
        }
    })
}

/// Extracts a readable message from a panic payload for diagnostics.
fn panic_message(payload: &(dyn std::any::Any + Send)) -> String {
    payload
        .downcast_ref::<&str>()
        .map(|message| (*message).to_owned())
        .or_else(|| payload.downcast_ref::<String>().cloned())
        .unwrap_or_else(|| "unknown panic".to_owned())
}

/// Runs verified cleanup, converting a panic into a cleanup failure so the
/// slot is still quarantined and completion is still published.
pub(super) fn cleanup_guarded(
    adapter: &AgentBrowserAdapter,
    lease: &Lease,
    started: Instant,
    run: &CaseRun,
) -> Option<MeasurementFailure> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        adapter.cleanup_at(lease, started, Some(&run.token()))
    }))
    .unwrap_or_else(|payload| {
        Some(MeasurementFailure::Cleanup(format!(
            "cleanup panicked before verification completed: {}",
            panic_message(payload.as_ref())
        )))
    })
}
