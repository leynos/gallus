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
        Slot,
        admission::AdmissionGuard,
        cleanup::{CleanupInputs, CleanupReport},
        execute,
        rows,
        trace::failure_category,
    },
    case::{BatchOutcome, MeasurementFailure, MeasurementOutcome},
};

/// Marks the slot quarantined for a cleanup failure without emitting telemetry,
/// so admission and quarantine state are in place before any callback that may
/// panic.
fn mark_quarantined(slot: &mut Slot, outcome: &MeasurementOutcome) {
    let Some(failure) = &outcome.cleanup else {
        return;
    };
    slot.quarantined = Some(failure.to_string());
}

impl AgentBrowserAdapter {
    /// Emits the quarantine metric and event for a cleanup failure.
    fn emit_quarantine(&self, outcome: &MeasurementOutcome, generation: u64) {
        let Some(failure) = &outcome.cleanup else {
            return;
        };
        metrics::counter!(
            "gallus.browser.quarantine",
            "category" => failure_category(failure)
        )
        .increment(1);
        tracing::warn!(
            adapter_id = self.id,
            generation,
            category = failure_category(failure),
            "browser adapter entered quarantine"
        );
    }

    /// Quarantines the slot when a supervisor panic leaves lease ownership
    /// unverified, even if the panic happened before normal quarantine
    /// recording.
    pub(super) fn quarantine_panicked_case(&self, detail: String) {
        let mut slot = self
            .slot
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if slot.quarantined.is_none() {
            slot.quarantined = Some(detail);
        }
    }
}

/// A slot and admission held for one case before its lease is acquired.
struct PreparedCase<'a> {
    slot: MutexGuard<'a, Slot>,
    admission: AdmissionGuard,
    generation: u64,
}

/// Owns the slot and admission while a case may still hold a lease.
///
/// Dropping the guard after a lease was acquired but before cleanup was
/// verified keeps process-wide admission withheld and quarantines the slot, so
/// an unexpected panic cannot release a possibly live browser tree.
struct OwnershipGuard<'a, 'r> {
    adapter: &'a AgentBrowserAdapter,
    run: &'r CaseRun,
    slot: Option<MutexGuard<'a, Slot>>,
    admission: Option<AdmissionGuard>,
    generation: u64,
    is_finished: bool,
}

impl<'a, 'r> OwnershipGuard<'a, 'r> {
    fn new(adapter: &'a AgentBrowserAdapter, run: &'r CaseRun, prepared: PreparedCase<'a>) -> Self {
        let PreparedCase {
            slot,
            admission,
            generation,
        } = prepared;
        Self {
            adapter,
            run,
            slot: Some(slot),
            admission: Some(admission),
            generation,
            is_finished: false,
        }
    }

    fn finish(mut self, outcome: &MeasurementOutcome, is_ownership_verified: bool) {
        let should_withhold = self.run.has_lease_ownership() && !is_ownership_verified;
        self.is_finished = true;
        self.release(should_withhold, outcome.cleanup.is_some());
    }

    fn release(&mut self, should_withhold: bool, has_cleanup_failure: bool) {
        self.slot = None;
        let Some(admission) = self.admission.take() else {
            return;
        };
        if !should_withhold {
            drop(admission);
            return;
        }
        admission.withhold();
        self.log_withheld(has_cleanup_failure);
    }

    fn log_withheld(&self, has_cleanup_failure: bool) {
        if has_cleanup_failure && !std::thread::panicking() {
            tracing::warn!(
                adapter_id = self.adapter.id,
                generation = self.generation,
                category = "unverified_cleanup",
                "process-wide browser admission withheld after unverified cleanup"
            );
        }
    }
}

impl Drop for OwnershipGuard<'_, '_> {
    fn drop(&mut self) {
        if self.is_finished {
            return;
        }
        let is_unverified = self.run.has_lease_ownership() && !self.run.is_ownership_verified();
        if is_unverified && let Some(case_slot) = self.slot.as_mut() {
            mark_quarantined(
                case_slot,
                &rows::failure_outcome(MeasurementFailure::Cleanup(
                    "the case supervisor panicked before cleanup was verified".to_owned(),
                )),
            );
        }
        self.release(is_unverified, is_unverified);
    }
}

/// Runs one supervised case and returns the final outcome and whether cleanup
/// ownership was verified.
pub(super) fn supervise(
    adapter: &AgentBrowserAdapter,
    run: &CaseRun,
) -> (MeasurementOutcome, bool) {
    let started = run.started();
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
    let generation = prepared.generation;
    let mut ownership = OwnershipGuard::new(adapter, run, prepared);
    let span = tracing::info_span!("agent_browser.case", adapter_id = adapter.id, generation);
    let _case_span = span.enter();
    let (outcome, is_ownership_verified) = measure_on_lease(adapter, run, generation, started);
    run.publish_pending_outcome(outcome.clone(), is_ownership_verified);
    if let Some(case_slot) = ownership.slot.as_mut() {
        mark_quarantined(case_slot, &outcome);
    }
    ownership.finish(&outcome, is_ownership_verified);
    adapter.emit_quarantine(&outcome, generation);
    adapter.record_outcome_metrics(&outcome, started);
    (outcome, is_ownership_verified)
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
    if adapter.measurement_remaining_at(started).is_zero() {
        return Err(Box::new(finish_without_lease(
            adapter,
            launch_timeout_outcome(),
            started,
        )));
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

/// Builds the no-lease outcome when the deadline expired before a launch.
fn launch_timeout_outcome() -> MeasurementOutcome {
    rows::failure_outcome(execute::launch_timeout_failure())
}

/// Obtains the lease, runs the stages, then verifies cleanup for that lease.
fn measure_on_lease(
    adapter: &AgentBrowserAdapter,
    run: &CaseRun,
    generation: u64,
    started: Instant,
) -> (MeasurementOutcome, bool) {
    if adapter.measurement_remaining_at(started).is_zero() {
        return (launch_timeout_outcome(), true);
    }
    let lease = match adapter.acquire_lease(generation) {
        Ok(lease) => lease,
        Err(outcome) => return (*outcome, true),
    };
    run.publish_lease_acquired();
    run.publish_evidence(lease.evidence(BatchOutcome::Unobserved));
    let execution = if adapter.measurement_remaining_at(started).is_zero() {
        execute::timed_out_before_launch(run)
    } else {
        let request = run.shared.request.borrowed();
        let inputs = execute::StageInputs {
            lease: &lease,
            request: &request,
            started,
            run,
        };
        run_guarded(adapter, &inputs, run)
    };
    let cleanup_inputs = CleanupInputs {
        lease: &lease,
        case_started: started,
        cancellation: Some(&run.token()),
        should_close: execution.has_launched,
    };
    let CleanupReport {
        failure,
        is_ownership_verified,
    } = cleanup_guarded(adapter, &cleanup_inputs);
    if is_ownership_verified {
        run.publish_ownership_verified();
    }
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
            has_launched: true,
        }
    })
}

/// Extracts a readable message from a panic payload for diagnostics.
pub(super) fn panic_message(payload: &(dyn std::any::Any + Send)) -> String {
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
    inputs: &CleanupInputs<'_>,
) -> CleanupReport {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| adapter.cleanup_at(inputs)))
        .unwrap_or_else(|payload| CleanupReport {
            failure: Some(MeasurementFailure::Cleanup(format!(
                "cleanup panicked before verification completed: {}",
                panic_message(payload.as_ref())
            ))),
            is_ownership_verified: false,
        })
}
