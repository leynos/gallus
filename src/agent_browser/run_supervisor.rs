//! The supervisor body and panic guards for one supervised case run.
//!
//! Keeping the phase order in one place makes it clear that admission, lease,
//! measurement, verified cleanup, quarantine and outcome publication always
//! run for a held lease, even when a stage or cleanup panics.

use std::{sync::MutexGuard, time::Instant};

use super::CaseRun;
use crate::{
    agent_browser::{
        AgentBrowserAdapter,
        Lease,
        Slot,
        admission::AdmissionGuard,
        cleanup::CleanupReport,
        execute,
        rows,
    },
    case::{BatchOutcome, MeasurementFailure, MeasurementOutcome},
};

/// A slot and admission held for one case before its lease is acquired.
struct PreparedCase<'a> {
    slot: MutexGuard<'a, Slot>,
    admission: AdmissionGuard,
    generation: u64,
}

/// Runs one supervised case and returns the final outcome and whether cleanup
/// ownership was verified.
pub(super) fn supervise(
    adapter: &AgentBrowserAdapter,
    run: &CaseRun,
) -> (MeasurementOutcome, bool) {
    let started = adapter.support.clock.now();
    match prepare_case(adapter, run, started) {
        Ok(prepared) => run_prepared(adapter, run, prepared, started),
        // A case rejected before a lease has no cleanup ownership to verify.
        Err(outcome) => (*outcome, true),
    }
}

/// Runs the measurement and releases ownership for one prepared case.
fn run_prepared(
    adapter: &AgentBrowserAdapter,
    run: &CaseRun,
    prepared: PreparedCase<'_>,
    started: Instant,
) -> (MeasurementOutcome, bool) {
    let PreparedCase {
        mut slot,
        admission,
        generation,
    } = prepared;
    let span = tracing::info_span!("agent_browser.case", adapter_id = adapter.id, generation);
    let _case_span = span.enter();
    let (outcome, is_ownership_verified) = measure_on_lease(adapter, run, generation, started);
    adapter.record_quarantine(&mut slot, &outcome, generation);
    adapter.record_outcome_metrics(&outcome, started);
    let should_withhold_admission = outcome.cleanup.is_some() && !is_ownership_verified;
    drop(slot);
    release_admission(admission, adapter.id, generation, should_withhold_admission);
    (outcome, is_ownership_verified)
}

/// Releases process-wide admission, withholding it after unverified cleanup.
fn release_admission(
    admission: AdmissionGuard,
    adapter_id: u64,
    generation: u64,
    should_withhold: bool,
) {
    if should_withhold {
        admission.withhold();
        tracing::warn!(
            adapter_id,
            generation,
            category = "unverified_cleanup",
            "process-wide browser admission withheld after unverified cleanup"
        );
    } else {
        drop(admission);
    }
}

/// Opens the adapter slot, takes process-wide admission, and checks for a
/// cancellation that arrived before the lease was acquired.
fn prepare_case<'a>(
    adapter: &'a AgentBrowserAdapter,
    run: &CaseRun,
    started: Instant,
) -> Result<PreparedCase<'a>, Box<MeasurementOutcome>> {
    if run.is_cancelled() {
        return Err(Box::new(cancelled_without_lease(adapter, started)));
    }
    // Check the adapter's own quarantine before asking for process-wide
    // admission, so a quarantined adapter keeps reporting `Quarantined` even
    // when an earlier unverified cleanup withheld the shared gate.
    let (slot, generation) = match adapter.open_case() {
        Ok(opened) => opened,
        Err(outcome) => return Err(Box::new(finish_without_lease(adapter, *outcome, started))),
    };
    let Some(admission) = adapter.support.admission.try_acquire() else {
        let outcome = *adapter.busy_outcome();
        return Err(Box::new(finish_without_lease(adapter, outcome, started)));
    };
    let prepared = PreparedCase {
        slot,
        admission,
        generation,
    };
    run.publish_generation(generation);
    if run.is_cancelled() {
        drop(prepared);
        return Err(Box::new(cancelled_without_lease(adapter, started)));
    }
    Ok(prepared)
}

/// Records and returns a terminal outcome reached without acquiring a lease.
fn finish_without_lease(
    adapter: &AgentBrowserAdapter,
    outcome: MeasurementOutcome,
    started: Instant,
) -> MeasurementOutcome {
    adapter.record_outcome_metrics(&outcome, started);
    outcome
}

/// Records and returns a terminal cancellation reached before lease ownership.
fn cancelled_without_lease(adapter: &AgentBrowserAdapter, started: Instant) -> MeasurementOutcome {
    finish_without_lease(
        adapter,
        rows::failure_outcome(MeasurementFailure::Cancelled {
            batch: BatchOutcome::Unobserved,
        }),
        started,
    )
}

/// Obtains the lease, runs the stages, then verifies cleanup for that lease.
fn measure_on_lease(
    adapter: &AgentBrowserAdapter,
    run: &CaseRun,
    generation: u64,
    started: Instant,
) -> (MeasurementOutcome, bool) {
    let lease = match adapter.acquire_lease(generation) {
        Ok(lease) => lease,
        Err(outcome) => return (*outcome, false),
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
    let CleanupReport {
        failure,
        is_ownership_verified,
    } = cleanup_guarded(adapter, &lease, started, run);
    let outcome = rows::assemble(execution.measured, failure, &lease, execution.batch);
    (outcome, is_ownership_verified)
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
        run.publish_failure_with_batch(BatchOutcome::Unobserved, &failure);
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

/// Runs verified cleanup, converting a panic into an unverified cleanup
/// failure so the slot is still quarantined and completion is still published.
pub(super) fn cleanup_guarded(
    adapter: &AgentBrowserAdapter,
    lease: &Lease,
    started: Instant,
    run: &CaseRun,
) -> CleanupReport {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        adapter.cleanup_at(lease, started, Some(&run.token()))
    }))
    .unwrap_or_else(|payload| CleanupReport {
        failure: Some(MeasurementFailure::Cleanup(format!(
            "cleanup panicked before verification completed: {}",
            panic_message(payload.as_ref())
        ))),
        is_ownership_verified: false,
    })
}
