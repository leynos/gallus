//! Bounded caller observation of a supervised case run.
//!
//! The wait methods return the final result when the supervisor finishes in
//! time, or a coherent partial report with a cleanup-pending failure when the
//! caller's allowance expires. Waiting and expiry methods are read-only in
//! effect: they return the observed expiry interval so callers report it at
//! their boundary.

use std::time::{Duration, Instant};

use super::{CaseRun, RunShared, RunState, lock_state};
use crate::case::{BatchOutcome, MeasurementFailure, MeasurementOutcome};

/// The outcome of one bounded wait and the interval when it expired.
#[derive(Debug, Clone)]
pub struct WaitOutcome {
    outcome: MeasurementOutcome,
    expired_after: Option<Duration>,
}

impl WaitOutcome {
    const fn completed(outcome: MeasurementOutcome) -> Self {
        Self {
            outcome,
            expired_after: None,
        }
    }

    const fn expired(outcome: MeasurementOutcome, elapsed: Duration) -> Self {
        Self {
            outcome,
            expired_after: Some(elapsed),
        }
    }

    /// Returns the caller wait interval when the wait expired pending cleanup.
    ///
    /// # Returns
    ///
    /// `Some(elapsed)` when the caller's allowance expired before completion;
    /// `None` when the supervisor finished in time.
    #[must_use]
    pub const fn expired_after(&self) -> Option<Duration> { self.expired_after }

    /// Borrows the raw measurement outcome observed by the wait.
    ///
    /// # Returns
    ///
    /// The completed or cleanup-pending measurement outcome.
    #[must_use]
    pub const fn outcome(&self) -> &MeasurementOutcome { &self.outcome }

    /// Consumes the observation and returns its raw measurement outcome.
    ///
    /// # Returns
    ///
    /// The completed or cleanup-pending measurement outcome.
    #[must_use]
    pub fn into_outcome(self) -> MeasurementOutcome { self.outcome }
}

impl CaseRun {
    /// Reports whether the supervisor has completed cleanup and published the
    /// final outcome.
    ///
    /// # Returns
    ///
    /// `true` after the final outcome is available.
    #[must_use]
    pub fn is_finished(&self) -> bool { lock_state(&self.shared).is_finished }

    /// Waits for the final outcome only up to `budget`.
    ///
    /// On expiry the best available report is returned with a cleanup-pending
    /// failure; the supervisor keeps ownership until cleanup is verified. The
    /// returned observation carries the expiry interval so a caller can record
    /// pending-expiry telemetry at its own boundary.
    ///
    /// # Parameters
    ///
    /// - `budget`: the whole-case allowance for the caller's wait.
    ///
    /// # Returns
    ///
    /// The wait outcome and optional pending-expiry interval.
    #[must_use]
    pub fn wait_until(&self, budget: Duration) -> WaitOutcome {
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
    /// The wait outcome and optional pending-expiry interval.
    #[must_use]
    pub fn wait_until_since(&self, started: Instant, budget: Duration) -> WaitOutcome {
        let clock = self.shared.clock.as_ref();
        let deadline = started.checked_add(budget);
        let mut state = lock_state(&self.shared);
        loop {
            if let Some(outcome) = state.outcome.clone() {
                return WaitOutcome::completed(outcome);
            }
            let Some(remaining) =
                deadline.map(|limit| limit.saturating_duration_since(clock.now()))
            else {
                state = wait_state(&self.shared, state);
                continue;
            };
            if remaining.is_zero() {
                let outcome = pending_outcome(&state);
                let elapsed = clock.now().saturating_duration_since(started);
                drop(state);
                return WaitOutcome::expired(outcome, elapsed);
            }
            let (next, waited) = wait_for_state(&self.shared, state, remaining);
            state = next;
            if state.outcome.is_none() && waited.timed_out() {
                let outcome = pending_outcome(&state);
                let elapsed = clock.now().saturating_duration_since(started);
                drop(state);
                return WaitOutcome::expired(outcome, elapsed);
            }
        }
    }

    /// Returns the outcome after a polling caller's wait has elapsed.
    ///
    /// If the supervisor already finished, its final outcome is returned
    /// unchanged and `expired_after` is `None`. Otherwise the latest partial
    /// report is returned with cleanup pending while the supervisor retains
    /// ownership, and `expired_after` carries `elapsed` for the caller to
    /// report through its observer.
    ///
    /// # Parameters
    ///
    /// - `elapsed`: the caller's measured wait interval.
    ///
    /// # Returns
    ///
    /// The final or cleanup-pending wait outcome.
    #[must_use]
    pub fn expire_wait(&self, elapsed: Duration) -> WaitOutcome {
        let state = lock_state(&self.shared);
        if let Some(outcome) = state.outcome.clone() {
            return WaitOutcome::completed(outcome);
        }
        let pending = pending_outcome(&state);
        drop(state);
        WaitOutcome::expired(pending, elapsed)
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
            .unwrap_or_else(|| pending_outcome(&state))
    }

    /// Returns the raw partial outcome carrying the cancellation request.
    ///
    /// Returns `None` when no evidence has been accumulated yet, so a
    /// cancellation before lease acquisition never invents a session. Callers
    /// render the raw outcome at their boundary.
    ///
    /// # Returns
    ///
    /// The latest validated outcome with cancellation as its primary failure,
    /// or `None` before a lease exists.
    #[must_use]
    pub fn cancellation_outcome(&self) -> Option<MeasurementOutcome> {
        let state = lock_state(&self.shared);
        let progress = &state.progress;
        if progress.evidence.is_none() && progress.measurement.is_none() {
            return None;
        }
        // A confirmed protocol or transport failure outranks the cancellation
        // in the report, while a missing failure becomes cancellation. The
        // latest validated evidence is retained either way.
        let pending = state.pending_outcome.as_ref();
        let failure = progress
            .failure
            .clone()
            .or_else(|| pending.and_then(|outcome| outcome.failure.clone()))
            .unwrap_or(MeasurementFailure::Cancelled {
                batch: BatchOutcome::Unobserved,
            });
        let cleanup = cancellation_cleanup(&state);
        Some(MeasurementOutcome {
            measurement: progress
                .measurement
                .clone()
                .or_else(|| pending.and_then(|outcome| outcome.measurement.clone())),
            failure: Some(failure),
            cleanup,
            evidence: progress
                .evidence
                .clone()
                .or_else(|| pending.and_then(|outcome| outcome.evidence.clone())),
        })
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

/// Reports for one cancellation snapshot what is known about cleanup.
///
/// A finished run exposes its final cleanup record. While the supervisor is
/// still unwinding or stalled in telemetry after publishing its pending
/// outcome, a known failure is retained and an unverified ownership handoff
/// remains explicit, so an interrupt report neither omits evidence nor claims
/// ownership was fully handed back.
fn cancellation_cleanup(state: &RunState) -> Option<MeasurementFailure> {
    if let Some(outcome) = &state.outcome {
        return outcome.cleanup.clone();
    }
    let known = state
        .pending_outcome
        .as_ref()
        .and_then(|outcome| outcome.cleanup.clone());
    if !state.pending_is_ownership_verified {
        if state.pending_outcome.is_some() {
            return Some(known.map_or_else(
                || {
                    MeasurementFailure::Cleanup(
                        "cleanup ownership handoff remains unfinished".to_owned(),
                    )
                },
                |failure| with_pending_handoff(&failure),
            ));
        }
        return None;
    }
    known
}

/// Builds the cleanup-pending report from the latest progress and any known
/// cleanup failure, while keeping the unfinished ownership handoff explicit.
fn pending_outcome(state: &RunState) -> MeasurementOutcome {
    let progress = &state.progress;
    let pending = state.pending_outcome.as_ref();
    let cleanup = known_cleanup(state).map_or_else(
        || {
            MeasurementFailure::Cleanup(
                "cleanup is still pending after the whole-case deadline".to_owned(),
            )
        },
        |failure| {
            MeasurementFailure::Cleanup(format!(
                "{}; cleanup is still pending after the whole-case deadline",
                cleanup_detail(&failure)
            ))
        },
    );
    MeasurementOutcome {
        measurement: progress
            .measurement
            .clone()
            .or_else(|| pending.and_then(|outcome| outcome.measurement.clone())),
        failure: progress
            .failure
            .clone()
            .or_else(|| pending.and_then(|outcome| outcome.failure.clone())),
        cleanup: Some(cleanup),
        evidence: progress
            .evidence
            .clone()
            .or_else(|| pending.and_then(|outcome| outcome.evidence.clone())),
    }
}

/// Returns the completed cleanup failure or pending evidence already published
/// by the supervisor, if any.
fn known_cleanup(state: &RunState) -> Option<MeasurementFailure> {
    state
        .outcome
        .as_ref()
        .and_then(|outcome| outcome.cleanup.clone())
        .or_else(|| {
            state
                .pending_outcome
                .as_ref()
                .and_then(|outcome| outcome.cleanup.clone())
        })
}

/// Appends the unfinished ownership handoff to a known cleanup failure.
fn with_pending_handoff(failure: &MeasurementFailure) -> MeasurementFailure {
    MeasurementFailure::Cleanup(format!(
        "{}; cleanup ownership handoff remains unfinished",
        cleanup_detail(failure)
    ))
}

/// Extracts a cleanup failure detail without nesting repeated prefixes.
fn cleanup_detail(failure: &MeasurementFailure) -> String {
    match failure {
        MeasurementFailure::Cleanup(detail) => detail.clone(),
        other => other.to_string(),
    }
}
