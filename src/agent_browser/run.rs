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
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};

use super::{AgentBrowserAdapter, trace::Clock};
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

#[path = "run_observer.rs"]
mod observer;
#[path = "run_start.rs"]
mod start;
#[path = "run_supervisor.rs"]
mod supervisor;
#[path = "run_wait.rs"]
mod wait;

pub use observer::CaseRunObserver;
pub use wait::WaitOutcome;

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
    /// The completed measurement and cleanup record, published before
    /// telemetry so an unexpected panic can retain cleanup ownership state.
    pending_outcome: Option<MeasurementOutcome>,
    /// Whether the pending outcome's cleanup ownership was verified.
    pending_is_ownership_verified: bool,
    is_finished: bool,
    has_unverified_cleanup: bool,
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
    has_lease: AtomicBool,
    is_ownership_verified: AtomicBool,
    state: Mutex<RunState>,
    completion: Condvar,
    cancellation: CancellationToken,
    case_budget: Duration,
    started: Instant,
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
        let started = adapter.now();
        start::start(adapter, request, cancellation, started)
    }

    /// Starts a supervised case whose whole-case budget began at `started`.
    ///
    /// Callers that capture a deadline before dispatch pass that same instant
    /// so dispatch, admission and lease-acquisition time all count against the
    /// supervisor's deadline.
    ///
    /// # Parameters
    ///
    /// - `adapter`: the adapter whose admission and slot the case owns.
    /// - `request`: owned case inputs that outlive the caller's borrow.
    /// - `cancellation`: the per-invocation cancellation token.
    /// - `started`: the monotonic instant when the caller's budget began.
    ///
    /// # Returns
    ///
    /// A handle that observes progress and bounded completion; dropping it does
    /// not stop the supervisor or release its ownership.
    ///
    /// # Examples
    ///
    /// ```rust
    /// use gallus::{
    ///     agent_browser::{AgentBrowserAdapter, CaseRun},
    ///     case::{CancellationToken, OwnedCaseRequest},
    /// };
    ///
    /// fn start_example(
    ///     adapter: &AgentBrowserAdapter,
    ///     request: OwnedCaseRequest,
    ///     started: std::time::Instant,
    /// ) -> CaseRun {
    ///     CaseRun::start_at(adapter.clone(), request, CancellationToken::new(), started)
    /// }
    /// # let _ = start_example;
    /// ```
    #[must_use]
    pub fn start_at(
        adapter: AgentBrowserAdapter,
        request: OwnedCaseRequest,
        cancellation: CancellationToken,
        started: Instant,
    ) -> Self {
        start::start(adapter, request, cancellation, started)
    }

    /// Requests cancellation of this case.
    ///
    /// Cancellation affects only this invocation. Cleanup continues after the
    /// request and releases ownership only once verified. This method only
    /// signals the token; call [`Self::observer`] at a caller boundary to
    /// record the request.
    pub fn cancel(&self) { self.shared.cancellation.cancel(); }

    /// Returns a telemetry observer for caller-visible run transitions.
    ///
    /// Waiting and cancellation methods stay read-only in effect; callers that
    /// record a cancellation request or pending wait expiry use this observer
    /// at their boundary.
    ///
    /// # Returns
    ///
    /// An observer carrying this run's identity and adopted lease generation.
    #[must_use]
    pub fn observer(&self) -> CaseRunObserver { CaseRunObserver::new(Arc::clone(&self.shared)) }

    /// Returns the current instant from this run's injected monotonic clock.
    ///
    /// # Returns
    ///
    /// The instant observed by the adapter clock shared with this run.
    #[must_use]
    pub fn now(&self) -> Instant { self.shared.clock.now() }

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

    fn generation_value(&self) -> u64 { self.shared.generation_value() }

    /// Reports whether cancellation has been requested.
    ///
    /// # Returns
    ///
    /// `true` once this run's token has been cancelled.
    #[must_use]
    pub fn is_cancelled(&self) -> bool { self.shared.cancellation.is_cancelled() }

    /// Reports whether the supervisor finished with cleanup ownership
    /// unverified.
    ///
    /// # Returns
    ///
    /// `false` while unfinished and when a cleanup failure was accompanied by
    /// a clean survivor rescan that verified ownership; `true` after a
    /// finished run whose cleanup ownership remains unverified.
    #[must_use]
    pub fn has_unverified_cleanup(&self) -> bool { lock_state(&self.shared).has_unverified_cleanup }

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

    pub(super) fn started(&self) -> Instant { self.shared.started }

    pub(crate) fn publish_evidence(&self, evidence: SessionEvidence) {
        self.publish_generation(evidence.generation);
        let mut state = lock_state(&self.shared);
        state.progress.evidence = Some(evidence);
    }

    pub(super) fn publish_generation(&self, generation: u64) {
        self.shared.generation.store(generation, Ordering::Relaxed);
    }

    pub(super) fn publish_lease_acquired(&self) {
        self.shared.has_lease.store(true, Ordering::Release);
    }

    pub(super) fn publish_ownership_verified(&self) {
        self.shared
            .is_ownership_verified
            .store(true, Ordering::Release);
    }

    pub(super) fn has_lease_ownership(&self) -> bool {
        self.shared.has_lease.load(Ordering::Acquire)
    }

    pub(super) fn is_ownership_verified(&self) -> bool {
        self.shared.is_ownership_verified.load(Ordering::Acquire)
    }

    pub(super) fn publish_pending_outcome(
        &self,
        outcome: MeasurementOutcome,
        is_ownership_verified: bool,
    ) {
        let mut state = lock_state(&self.shared);
        state.pending_outcome = Some(outcome);
        state.pending_is_ownership_verified = is_ownership_verified;
    }

    pub(super) fn pending_outcome(&self) -> Option<(MeasurementOutcome, bool)> {
        let state = lock_state(&self.shared);
        state
            .pending_outcome
            .clone()
            .map(|outcome| (outcome, state.pending_is_ownership_verified))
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

    fn finish(&self, outcome: MeasurementOutcome, is_ownership_verified: bool) {
        let has_unverified_cleanup = outcome.cleanup.is_some() && !is_ownership_verified;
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
        state.pending_outcome = None;
        state.pending_is_ownership_verified = false;
        state.has_unverified_cleanup = has_unverified_cleanup;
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

impl RunShared {
    fn generation_value(&self) -> u64 { self.generation.load(Ordering::Relaxed) }
}

/// Renders a raw measurement outcome against the run's owned case inputs.
///
/// Keeping result rendering at the caller boundary leaves [`CaseRun`] limited
/// to state, waiting and cancellation control.
///
/// # Parameters
///
/// - `run`: the supervised run whose request owns the case inputs.
/// - `outcome`: the raw measurement outcome to render.
///
/// # Returns
///
/// The evaluated case result for `outcome`.
#[must_use]
pub fn render_case_result(run: &CaseRun, outcome: &MeasurementOutcome) -> CaseResult {
    outcome_case(&run.shared.request.borrowed(), outcome)
}
