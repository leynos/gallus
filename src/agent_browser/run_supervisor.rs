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
        return rows::failure_outcome(MeasurementFailure::Cancelled);
    }
    let Some(admission) = adapter.support.admission.try_acquire() else {
        return *adapter.busy_outcome();
    };
    let (mut slot, generation) = match adapter.open_case() {
        Ok(opened) => opened,
        Err(outcome) => return *outcome,
    };
    if run.is_cancelled() {
        return rows::failure_outcome(MeasurementFailure::Cancelled);
    }
    let span = tracing::info_span!("agent_browser.case", adapter_id = adapter.id, generation);
    let _case_span = span.enter();
    let lease = match adapter.acquire_lease(generation) {
        Ok(lease) => lease,
        Err(outcome) => return *outcome,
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
    .unwrap_or_else(|_| {
        let failure = MeasurementFailure::Transport("the case execution panicked".to_owned());
        run.publish_failure(&failure);
        execute::Execution {
            batch: BatchOutcome::Unobserved,
            measured: Err(failure),
        }
    })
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
    .unwrap_or_else(|_| {
        Some(MeasurementFailure::Cleanup(
            "cleanup panicked before verification completed".to_owned(),
        ))
    })
}
