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
    sync::{
        Arc,
        Condvar,
        Mutex,
        MutexGuard,
        atomic::{AtomicU64, Ordering},
    },
    time::Duration,
};

use super::{
    AgentBrowserAdapter,
    trace::{Clock, record_cancellation_request},
};
use crate::case::{
    BatchOutcome,
    CancellationToken,
    Measurement,
    MeasurementFailure,
    MeasurementOutcome,
    OwnedCaseRequest,
    SessionEvidence,
};

#[path = "run_start.rs"]
mod start;
#[path = "run_supervisor.rs"]
mod supervisor;
#[path = "run_wait.rs"]
mod wait;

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
    adapter_id: u64,
    generation: AtomicU64,
    state: Mutex<RunState>,
    completion: Condvar,
    cancellation: CancellationToken,
    case_budget: Duration,
    clock: Arc<dyn Clock>,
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
        start::start(adapter, request, cancellation)
    }

    /// Requests cancellation of this case.
    ///
    /// Cancellation affects only this invocation. Cleanup continues after the
    /// request and releases ownership only once verified.
    pub fn cancel(&self) {
        self.shared.cancellation.cancel();
        record_cancellation_request(self.shared.adapter_id, self.generation_value());
    }

    /// Returns the adapter identity that owns this case run.
    ///
    /// # Returns
    ///
    /// The adapter's process-wide identity, stable for every clone of the run.
    #[must_use]
    pub fn adapter_id(&self) -> u64 { self.shared.adapter_id }

    /// Returns the lease generation once the supervisor has acquired a lease.
    ///
    /// # Returns
    ///
    /// `Some(generation)` after lease acquisition, or `None` before it.
    #[must_use]
    pub fn generation(&self) -> Option<u64> {
        let generation = self.generation_value();
        (generation != 0).then_some(generation)
    }

    fn generation_value(&self) -> u64 { self.shared.generation.load(Ordering::Relaxed) }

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

    /// Returns the adapter's configured whole-case budget.
    ///
    /// # Returns
    ///
    /// The caller wait bound the supervisor owns.
    #[must_use]
    pub fn case_budget(&self) -> Duration { self.shared.case_budget }

    pub(crate) fn publish_evidence(&self, evidence: SessionEvidence) {
        self.publish_generation(evidence.generation);
        let mut state = lock_state(&self.shared);
        state.progress.evidence = Some(evidence);
    }

    pub(super) fn publish_generation(&self, generation: u64) {
        self.shared.generation.store(generation, Ordering::Relaxed);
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

    /// Publishes one stage failure together with the aggregate batch outcome.
    ///
    /// A concurrent snapshot therefore never observes a failure paired with a
    /// stale batch (for example `Cancelled` after a non-zero exit still showing
    /// `Unobserved`). One lock update keeps the two fields coherent.
    pub(crate) fn publish_failure_with_batch(
        &self,
        batch: BatchOutcome,
        failure: &MeasurementFailure,
    ) {
        let mut state = lock_state(&self.shared);
        if let Some(evidence) = &mut state.progress.evidence {
            evidence.batch = batch;
        }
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

fn lock_state(shared: &RunShared) -> MutexGuard<'_, RunState> {
    shared
        .state
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}
