//! Supervised ownership of one native width case.
//!
//! A [`CaseRun`] starts a detached supervisor thread that acquires admission,
//! owns the slot lock and lease, runs the staged measurement, and performs
//! verified cleanup. The caller observes a bounded completion notification and
//! the latest validated progress; returning early — because of cancellation or
//! the whole-case deadline — never releases admission or loses cleanup
//! ownership.
//!
//! ```rust
//! use gallus::{
//!     agent_browser::{AgentBrowserAdapter, CaseRun},
//!     case::{CancellationToken, OwnedCaseRequest},
//! };
//!
//! fn start_example(adapter: &AgentBrowserAdapter, request: OwnedCaseRequest) -> CaseRun {
//!     let token = CancellationToken::new();
//!     let run = CaseRun::start(adapter.clone(), request, token);
//!     run.cancel();
//!     run
//! }
//! # let _ = start_example;
//! ```

use std::{
    sync::{Arc, Condvar, Mutex, MutexGuard},
    thread,
    time::{Duration, Instant},
};

use super::{AgentBrowserAdapter, rows};
use crate::case::{
    BatchOutcome,
    CancellationToken,
    CaseResult,
    Measurement,
    MeasurementFailure,
    MeasurementOutcome,
    OwnedCaseRequest,
    SessionEvidence,
    outcome_case,
};

/// A structured report snapshot of one supervised run.
#[derive(Debug, Clone, Default)]
struct Progress {
    evidence: Option<SessionEvidence>,
    measurement: Option<Measurement>,
    failure: Option<MeasurementFailure>,
}

/// The state shared between a case run's caller and its supervisor.
#[derive(Debug, Default)]
struct RunState {
    progress: Progress,
    outcome: Option<MeasurementOutcome>,
    is_finished: bool,
}

/// A handle to one supervised native case run.
#[derive(Clone)]
pub struct CaseRun {
    shared: Arc<RunShared>,
}

struct RunShared {
    request: OwnedCaseRequest,
    state: Mutex<RunState>,
    completion: Condvar,
    cancellation: CancellationToken,
    case_budget: Duration,
}

impl CaseRun {
    /// Starts a supervised case on a detached supervisor thread.
    ///
    /// # Parameters
    ///
    /// - `adapter`: the adapter whose admission and slot the case owns.
    /// - `request`: owned case inputs that outlive the caller's borrow.
    /// - `cancellation`: the per-invocation cancellation token.
    ///
    /// # Returns
    ///
    /// A handle that observes progress and bounded completion; dropping it does
    /// not stop the supervisor or release its ownership.
    #[must_use]
    pub fn start(
        adapter: AgentBrowserAdapter,
        request: OwnedCaseRequest,
        cancellation: CancellationToken,
    ) -> Self {
        let shared = Arc::new(RunShared {
            request,
            state: Mutex::new(RunState::default()),
            completion: Condvar::new(),
            cancellation,
            case_budget: adapter.config.case_budget,
        });
        let run = Self {
            shared: Arc::clone(&shared),
        };
        let supervisor_run = run.clone();
        // The supervisor runs on a new thread, which does not inherit tracing
        // context, so capture the caller's current span to keep its events
        // attributable to the case's caller.
        let caller_span = tracing::Span::current();
        let spawned = thread::Builder::new()
            .name("gallus-width-case".to_owned())
            .spawn(move || {
                let _span = caller_span.enter();
                let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    supervise(&adapter, &supervisor_run)
                }))
                .unwrap_or_else(|_| {
                    rows::failure_outcome(MeasurementFailure::Transport(
                        "the case supervisor panicked".to_owned(),
                    ))
                });
                supervisor_run.finish(outcome);
            });
        if let Err(error) = spawned {
            run.finish(rows::failure_outcome(MeasurementFailure::Transport(
                format!("cannot start the case supervisor: {error}"),
            )));
        }
        run
    }

    /// Requests cancellation of this case.
    ///
    /// Cancellation affects only this invocation. Cleanup continues after the
    /// request and releases ownership only once verified.
    pub fn cancel(&self) { self.shared.cancellation.cancel(); }

    /// Reports whether cancellation has been requested.
    ///
    /// # Returns
    ///
    /// `true` once this run's token has been cancelled.
    #[must_use]
    pub fn is_cancelled(&self) -> bool { self.shared.cancellation.is_cancelled() }

    /// Returns a clone of this run's per-invocation cancellation token.
    ///
    /// # Returns
    ///
    /// A token that observes and requests cancellation for this run only.
    #[must_use]
    pub(crate) fn token(&self) -> CancellationToken { self.shared.cancellation.clone() }

    /// Reports whether the supervisor has completed cleanup and published the
    /// final outcome.
    ///
    /// # Returns
    ///
    /// `true` after the final outcome is available.
    #[must_use]
    pub fn is_finished(&self) -> bool { lock_state(&self.shared).is_finished }

    /// Waits for the whole-case deadline and returns the case result.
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
        let deadline = Instant::now().checked_add(budget);
        let mut state = lock_state(&self.shared);
        loop {
            if let Some(outcome) = state.outcome.clone() {
                return outcome;
            }
            let Some(remaining) =
                deadline.map(|limit| limit.saturating_duration_since(Instant::now()))
            else {
                state = wait_state(&self.shared, state);
                continue;
            };
            if remaining.is_zero() {
                return pending_outcome(&state.progress);
            }
            let (next, waited) = wait_for_state(&self.shared, state, remaining);
            state = next;
            if state.outcome.is_none() && waited.timed_out() {
                return pending_outcome(&state.progress);
            }
        }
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
            .unwrap_or(MeasurementFailure::Cancelled);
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

    /// Returns the adapter's configured whole-case budget.
    ///
    /// # Returns
    ///
    /// The caller wait bound the supervisor owns.
    #[must_use]
    pub fn case_budget(&self) -> Duration { self.shared.case_budget }

    pub(crate) fn publish_evidence(&self, evidence: SessionEvidence) {
        let mut state = lock_state(&self.shared);
        state.progress.evidence = Some(evidence);
    }

    pub(crate) fn update_batch(&self, batch: BatchOutcome) {
        let mut state = lock_state(&self.shared);
        if let Some(evidence) = &mut state.progress.evidence {
            evidence.batch = batch;
        }
    }

    pub(crate) fn publish_measurement(&self, measurement: &Measurement) {
        let mut state = lock_state(&self.shared);
        state.progress.evidence = Some(measurement.evidence.clone());
        state.progress.measurement = Some(measurement.clone());
    }

    pub(crate) fn publish_failure(&self, failure: &MeasurementFailure) {
        let mut state = lock_state(&self.shared);
        state.progress.failure = Some(failure.clone());
    }

    fn finish(&self, outcome: MeasurementOutcome) {
        let mut state = lock_state(&self.shared);
        if outcome.measurement.is_some() {
            state.progress.measurement.clone_from(&outcome.measurement);
        }
        if outcome.failure.is_some() {
            state.progress.failure.clone_from(&outcome.failure);
        }
        if outcome.evidence.is_some() {
            state.progress.evidence.clone_from(&outcome.evidence);
        }
        state.outcome = Some(outcome);
        state.is_finished = true;
        drop(state);
        self.shared.completion.notify_all();
    }
}

/// Runs one supervised case and returns the final outcome.
fn supervise(adapter: &AgentBrowserAdapter, run: &CaseRun) -> MeasurementOutcome {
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
    let inputs = super::execute::StageInputs {
        lease: &lease,
        request: &request,
        started,
        run,
    };
    let execution = adapter.execute_stages(&inputs);
    let cleanup = adapter.cleanup_at(&lease, started, Some(&run.token()));
    let outcome = rows::assemble(execution.measured, cleanup, &lease, execution.batch);
    adapter.record_quarantine(&mut slot, &outcome, generation);
    adapter.record_outcome_metrics(&outcome, started);
    drop(slot);
    drop(admission);
    outcome
}

fn lock_state(shared: &RunShared) -> MutexGuard<'_, RunState> {
    shared
        .state
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

fn wait_state<'a>(
    shared: &'a RunShared,
    state: MutexGuard<'a, RunState>,
) -> MutexGuard<'a, RunState> {
    shared
        .completion
        .wait(state)
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

fn wait_for_state<'a>(
    shared: &'a RunShared,
    state: MutexGuard<'a, RunState>,
    timeout: Duration,
) -> (MutexGuard<'a, RunState>, std::sync::WaitTimeoutResult) {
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
