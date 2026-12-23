//! Bounded caller observation of a supervised case run.
//!
//! The wait methods return the final result when the supervisor finishes in
//! time, or a coherent partial report with a cleanup-pending failure when the
//! caller's allowance expires. Pending expiry is recorded outside the
//! run-state lock, and a native expiry operation accepts the elapsed time
//! measured by a polling caller such as the Python boundary.

use std::time::{Duration, Instant};

use super::{CaseRun, Progress, RunShared, RunState, lock_state};
use crate::{
    agent_browser::trace::record_pending_expiry,
    case::{BatchOutcome, CaseResult, MeasurementFailure, MeasurementOutcome, outcome_case},
};

impl CaseRun {
    /// Reports whether the supervisor has completed cleanup and published the
    /// final outcome.
    ///
    /// # Returns
    ///
    /// `true` after the final outcome is available.
    #[must_use]
    pub fn is_finished(&self) -> bool { lock_state(&self.shared).is_finished }

    /// Waits up to `budget` and returns the case result.
    ///
    /// # Parameters
    ///
    /// - `budget`: the longest time that the caller waits.
    ///
    /// # Returns
    ///
    /// The evaluated result, which on a deadline expiry reports the pending
    /// cleanup failure while the supervisor retains ownership.
    #[must_use]
    pub fn wait_until_result(&self, budget: Duration) -> CaseResult {
        outcome_case(&self.shared.request.borrowed(), &self.wait_until(budget))
    }

    /// Waits for the supervisor to finish and returns the evaluated result.
    ///
    /// # Returns
    ///
    /// The evaluated result after verified cleanup completes.
    #[must_use]
    pub fn wait_completed_result(&self) -> CaseResult {
        outcome_case(&self.shared.request.borrowed(), &self.wait_completed())
    }

    /// Waits for the final outcome only up to `budget`.
    ///
    /// On expiry the best available report is returned with a cleanup-pending
    /// failure; the supervisor keeps ownership until cleanup is verified.
    ///
    /// # Parameters
    ///
    /// - `budget`: the whole-case allowance for the caller's wait.
    ///
    /// # Returns
    ///
    /// The final outcome, or the best available partial result marked pending.
    #[must_use]
    pub fn wait_until(&self, budget: Duration) -> MeasurementOutcome {
        let started = self.shared.clock.now();
        self.wait_until_since(started, budget)
    }

    /// Waits for the final outcome until `budget` has elapsed since `started`.
    ///
    /// Callers that start a case before waiting account for dispatch and
    /// registration time by passing the instant captured before that work.
    ///
    /// # Parameters
    ///
    /// - `started`: the monotonic start of the caller's whole-case allowance.
    /// - `budget`: the whole-case allowance measured from `started`.
    ///
    /// # Returns
    ///
    /// The final outcome, or the latest partial report marked cleanup-pending.
    #[must_use]
    pub fn wait_until_since(&self, started: Instant, budget: Duration) -> MeasurementOutcome {
        let clock = self.shared.clock.as_ref();
        let deadline = started.checked_add(budget);
        let mut state = lock_state(&self.shared);
        loop {
            if let Some(outcome) = state.outcome.clone() {
                return outcome;
            }
            let Some(remaining) =
                deadline.map(|limit| limit.saturating_duration_since(clock.now()))
            else {
                state = wait_state(&self.shared, state);
                continue;
            };
            if remaining.is_zero() {
                let outcome = pending_outcome(&state.progress);
                drop(state);
                self.emit_pending_expiry(clock.now().saturating_duration_since(started));
                return outcome;
            }
            let (next, waited) = wait_for_state(&self.shared, state, remaining);
            state = next;
            if state.outcome.is_none() && waited.timed_out() {
                let outcome = pending_outcome(&state.progress);
                drop(state);
                self.emit_pending_expiry(clock.now().saturating_duration_since(started));
                return outcome;
            }
        }
    }

    /// Returns the bounded result after a polling caller's wait has elapsed.
    ///
    /// If the supervisor already finished, its final result is returned
    /// unchanged and no pending-expiry event is recorded. Otherwise one expiry
    /// event records `elapsed`, the caller's actual wait, and the latest
    /// partial report is returned with cleanup pending while the supervisor
    /// retains ownership.
    ///
    /// # Parameters
    ///
    /// - `elapsed`: the caller's measured wait interval.
    ///
    /// # Returns
    ///
    /// The final result, or the partial report marked cleanup-pending.
    #[must_use]
    pub fn expire_wait_result(&self, elapsed: Duration) -> CaseResult {
        let outcome = self.expire_wait(elapsed);
        outcome_case(&self.shared.request.borrowed(), &outcome)
    }

    fn expire_wait(&self, elapsed: Duration) -> MeasurementOutcome {
        let state = lock_state(&self.shared);
        if let Some(outcome) = state.outcome.clone() {
            return outcome;
        }
        let pending = pending_outcome(&state.progress);
        let adapter_id = self.shared.adapter_id;
        let generation = self.generation_value();
        drop(state);
        record_pending_expiry(adapter_id, generation, elapsed);
        pending
    }

    fn emit_pending_expiry(&self, elapsed: Duration) {
        record_pending_expiry(self.shared.adapter_id, self.generation_value(), elapsed);
    }

    /// Waits for the supervisor to finish and returns the final outcome.
    ///
    /// # Returns
    ///
    /// The completed measurement outcome after verified cleanup.
    #[must_use]
    pub fn wait_completed(&self) -> MeasurementOutcome {
        let mut state = lock_state(&self.shared);
        while state.outcome.is_none() {
            state = wait_state(&self.shared, state);
        }
        state
            .outcome
            .clone()
            .unwrap_or_else(|| pending_outcome(&state.progress))
    }

    /// Builds the partial report carrying the cancellation request.
    ///
    /// Returns `None` when no evidence has been accumulated yet, so a
    /// cancellation before lease acquisition never invents a session.
    ///
    /// # Returns
    ///
    /// The latest validated report with cancellation as its primary failure,
    /// or `None` before a lease exists.
    #[must_use]
    pub fn cancellation_report(&self) -> Option<CaseResult> {
        let state = lock_state(&self.shared);
        let progress = &state.progress;
        if progress.evidence.is_none() && progress.measurement.is_none() {
            return None;
        }
        // A confirmed protocol or transport failure outranks the cancellation
        // in the report, while a missing failure becomes cancellation. The
        // latest validated evidence is retained either way.
        let failure = progress
            .failure
            .clone()
            .unwrap_or(MeasurementFailure::Cancelled {
                batch: BatchOutcome::Unobserved,
            });
        let cleanup = state
            .outcome
            .as_ref()
            .and_then(|outcome| outcome.cleanup.clone());
        let outcome = MeasurementOutcome {
            measurement: progress.measurement.clone(),
            failure: Some(failure),
            cleanup,
            evidence: progress.evidence.clone(),
        };
        Some(outcome_case(&self.shared.request.borrowed(), &outcome))
    }
}

fn wait_state<'a>(
    shared: &'a RunShared,
    state: std::sync::MutexGuard<'a, RunState>,
) -> std::sync::MutexGuard<'a, RunState> {
    shared
        .completion
        .wait(state)
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

fn wait_for_state<'a>(
    shared: &'a RunShared,
    state: std::sync::MutexGuard<'a, RunState>,
    timeout: Duration,
) -> (
    std::sync::MutexGuard<'a, RunState>,
    std::sync::WaitTimeoutResult,
) {
    shared
        .completion
        .wait_timeout(state, timeout)
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

fn pending_outcome(progress: &Progress) -> MeasurementOutcome {
    MeasurementOutcome {
        measurement: progress.measurement.clone(),
        failure: progress.failure.clone(),
        cleanup: Some(MeasurementFailure::Cleanup(
            "cleanup is still pending after the whole-case deadline".to_owned(),
        )),
        evidence: progress.evidence.clone(),
    }
}
