//! The agent-browser process adapter.
//!
//! One case owns one unique session, namespace, home directory, daemon, and
//! browser process tree. The adapter sends setup, readiness, and probe batches,
//! verifies every echoed command and response, and closes the session within
//! the cleanup budget on a best-effort basis: a synchronous termination or
//! directory removal that has already started may finish after the deadline.
//! A cleanup failure quarantines the adapter so a later case cannot reuse
//! uncertain state. A supervised case retains admission and cleanup ownership
//! after a caller deadline or cancellation. JSON, process handles, and session
//! names stay outside the domain.

mod admission;
mod cleanup;
mod cleanup_deadline;
mod close;
mod commands;
mod drain;
mod execute;
mod fs;
mod lease;
mod ownership;
mod process;
mod process_outcome;
mod process_streams;
mod process_wait;
mod protocol;
mod rows;
mod run;
mod termination;
mod trace;
#[cfg(test)]
mod width_driver;

use std::{
    path::PathBuf,
    sync::{
        Arc,
        Mutex,
        MutexGuard,
        TryLockError,
        atomic::{AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};

// Adapters can be constructed concurrently in tests, so a process-wide
// counter is the identity source that keeps their leases distinct. It carries
// no domain state; the value is used only in generated session and directory
// names.
static NEXT_ADAPTER: AtomicU64 = AtomicU64::new(0);

use admission::{Admission, GlobalAdmission};
pub use drain::DrainGuard;
use drain::{Outstanding, Registration};
use fs::{DirectoryOps, SystemDirectoryOps};
use lease::Lease;
/// Verified ownership of a case's process tree.
///
/// Exported so evidence lanes can verify a closed case left nothing behind
/// using exactly the rule the adapter applies at teardown.
pub use ownership::{CaseOwnership, OwnershipScan, scan_owned_processes};
use ownership::{ProcessTable, SystemProcessTable};
use process::{ProcessRunner, SystemRunner};
pub use run::{CaseRun, CaseRunObserver, WaitOutcome, render_case_result};
use trace::{Clock, SystemClock, failure_category, outcome_category};

use crate::case::{CaseRequest, MeasurementFailure, MeasurementOutcome, MeasurementPort};

/// The adapter's configuration.
#[derive(Debug, Clone)]
pub struct AgentBrowserConfig {
    /// The absolute agent-browser executable path.
    pub executable: PathBuf,
    /// An optional pinned browser executable.
    pub chrome: Option<PathBuf>,
    /// The root under which each case gets an owned scratch directory.
    pub scratch_root: PathBuf,
    /// The root under which each case gets a short runtime and socket directory.
    pub runtime_root: PathBuf,
    /// The root under which the dynamically provisioned browser is installed.
    pub browser_root: PathBuf,
    /// The whole-case deadline, including cleanup.
    pub case_budget: Duration,
    /// The part of `case_budget` reserved for cleanup.
    pub cleanup_budget: Duration,
    /// The grace between TERM and KILL for owned survivors.
    pub survivor_grace: Duration,
    /// The readiness wait passed to the `wait` command.
    pub readiness_budget: Duration,
}

impl AgentBrowserConfig {
    /// Builds a configuration with the slice's finite budgets.
    ///
    /// # Parameters
    ///
    /// - `executable`: the absolute agent-browser executable path.
    /// - `scratch_root`: an existing or creatable root for owned case directories.
    ///
    /// # Returns
    ///
    /// A configuration with the system temporary directory as its runtime root,
    /// a `gallus-browsers` directory under it as its browser root, a 30-second
    /// whole-case budget of which 5 seconds are reserved for
    /// cleanup, a 200 ms survivor grace, a 15-second readiness budget, no
    /// pinned browser, and no browser launch. This constructor is the single
    /// ambient composition point: callers that need isolation set
    /// `runtime_root` explicitly after construction.
    #[must_use]
    pub fn new(executable: PathBuf, scratch_root: PathBuf) -> Self {
        Self {
            executable,
            chrome: None,
            scratch_root,
            runtime_root: std::env::temp_dir(),
            browser_root: std::env::temp_dir().join("gallus-browsers"),
            case_budget: Duration::from_secs(30),
            cleanup_budget: Duration::from_secs(5),
            survivor_grace: Duration::from_millis(200),
            readiness_budget: Duration::from_secs(15),
        }
    }

    /// Selects a pinned browser executable.
    ///
    /// # Parameters
    ///
    /// - `chrome`: the absolute browser executable path.
    ///
    /// # Returns
    ///
    /// This configuration with the pinned browser set.
    #[must_use]
    pub fn with_chrome(mut self, chrome: PathBuf) -> Self {
        self.chrome = Some(chrome);
        self
    }
}

/// The single active-case slot.
#[derive(Debug, Default)]
struct Slot {
    quarantined: Option<String>,
    generation: u64,
}

/// Process, filesystem and clock dependencies grouped for injection.
///
/// The runner lives here with the process table, directory operations, clock
/// and admission so every effectful seam is owned by one value and tests can
/// replace any subset without a second constructor parameter.
#[derive(Clone)]
pub(crate) struct Support {
    pub(crate) runner: Arc<dyn ProcessRunner>,
    pub(crate) processes: Arc<dyn ProcessTable>,
    pub(crate) directories: Arc<dyn DirectoryOps>,
    pub(crate) clock: Arc<dyn Clock>,
    pub(crate) admission: Arc<dyn Admission>,
}

/// An adapter that measures one fresh case at a time.
///
/// Cloning an adapter shares its slot and counters, so a supervisor thread
/// cloned from the caller keeps the same ownership and quarantine state.
#[derive(Clone)]
pub struct AgentBrowserAdapter {
    support: Support,
    config: AgentBrowserConfig,
    slot: Arc<Mutex<Slot>>,
    outstanding: Arc<Outstanding>,
    id: u64,
    serial: Arc<AtomicU64>,
}

impl AgentBrowserAdapter {
    /// Builds an adapter that launches real processes.
    ///
    /// # Parameters
    ///
    /// - `config`: the executable, optional pinned browser, scratch root, and finite budgets.
    ///
    /// # Returns
    ///
    /// An adapter owning the single active-case slot. Construction launches no
    /// browser; each measurement acquires its own lease and session.
    #[must_use]
    pub fn new(config: AgentBrowserConfig) -> Self {
        Self::with_support(
            config,
            Support {
                runner: Arc::new(SystemRunner::default()),
                processes: Arc::new(SystemProcessTable),
                directories: Arc::new(SystemDirectoryOps),
                clock: Arc::new(SystemClock),
                admission: Arc::new(GlobalAdmission),
            },
        )
    }

    /// Builds an adapter with every effectful dependency injected.
    #[must_use]
    pub(crate) fn with_support(config: AgentBrowserConfig, support: Support) -> Self {
        Self {
            support,
            config,
            slot: Arc::new(Mutex::new(Slot::default())),
            outstanding: Arc::new(Outstanding::default()),
            id: NEXT_ADAPTER.fetch_add(1, Ordering::Relaxed),
            serial: Arc::new(AtomicU64::new(0)),
        }
    }

    /// Blocks until every supervisor started by this adapter has finished
    /// cleanup and released its slot and admission.
    ///
    /// A bounded `measure` can return before its supervisor finishes cleanup;
    /// callers that are about to exit the process should call `drain` first,
    /// so no owned browser tree or scratch directory outlives the process.
    /// Prefer [`Self::drain_guard`] for a scope that may unwind.
    pub fn drain(&self) { self.outstanding.wait_idle(); }

    /// Returns a guard that drains this adapter's supervisors when dropped.
    ///
    /// Hold the guard across assertions that may unwind after a bounded case
    /// returns with pending cleanup. Call [`DrainGuard::drain`] before
    /// inspecting process survivors; dropping the guard also waits during
    /// unwinding.
    ///
    /// # Examples
    ///
    /// ```
    /// use std::path::PathBuf;
    ///
    /// use gallus::agent_browser::{AgentBrowserAdapter, AgentBrowserConfig};
    ///
    /// let adapter = AgentBrowserAdapter::new(AgentBrowserConfig::new(
    ///     PathBuf::from("/usr/bin/agent-browser"),
    ///     PathBuf::from("/tmp/gallus-drain-example"),
    /// ));
    /// let guard = adapter.drain_guard();
    /// guard.drain();
    /// drop(guard);
    /// ```
    #[must_use]
    pub fn drain_guard(&self) -> DrainGuard { DrainGuard::new(self.clone()) }

    pub(crate) fn register_supervisor(&self) -> Registration { self.outstanding.register() }

    /// Returns the current instant from the adapter's injected clock.
    ///
    /// # Returns
    ///
    /// The adapter's monotonic clock reading, shared with supervised runs.
    #[must_use]
    pub fn now(&self) -> Instant { self.support.clock.now() }
}

impl MeasurementPort for AgentBrowserAdapter {
    /// Measures one case through a supervised run.
    ///
    /// The caller deadline starts before the supervisor is dispatched, so
    /// dispatch and registration time count against the whole-case budget. A
    /// cancellation or cleanup that outlasts the caller is retained by the
    /// supervisor, which keeps admission and the slot until cleanup is
    /// verified.
    fn measure(&self, request: &CaseRequest<'_>) -> MeasurementOutcome {
        let started = self.support.clock.now();
        let owned = crate::case::OwnedCaseRequest::new(
            request.contract.clone(),
            request.scenario.clone(),
            request.viewport,
        );
        let run = CaseRun::start(self.clone(), owned, crate::case::CancellationToken::new());
        let wait = run.wait_until_since(started, self.config.case_budget);
        if let Some(elapsed) = wait.expired_after() {
            run.observer().pending_expiry(elapsed);
        }
        wait.into_outcome()
    }
}

impl AgentBrowserAdapter {
    fn open_case(&self) -> Result<(MutexGuard<'_, Slot>, u64), Box<MeasurementOutcome>> {
        let mut slot = self.try_lock_slot()?;
        self.ensure_healthy(&slot)?;
        slot.generation = slot.generation.saturating_add(1);
        let generation = slot.generation;
        Ok((slot, generation))
    }

    fn try_lock_slot(&self) -> Result<MutexGuard<'_, Slot>, Box<MeasurementOutcome>> {
        match self.slot.try_lock() {
            Ok(guard) => Ok(guard),
            Err(TryLockError::WouldBlock) => Err(self.busy_outcome()),
            Err(TryLockError::Poisoned(_)) => Err(self.poisoned_outcome()),
        }
    }

    fn busy_outcome(&self) -> Box<MeasurementOutcome> {
        metrics::counter!("gallus.browser.busy").increment(1);
        tracing::debug!(
            adapter_id = self.id,
            category = "busy",
            "browser adapter rejected a concurrent case"
        );
        Box::new(rows::failure_outcome(MeasurementFailure::Busy))
    }

    fn poisoned_outcome(&self) -> Box<MeasurementOutcome> {
        tracing::error!(
            adapter_id = self.id,
            category = "quarantined",
            "browser adapter lock is poisoned"
        );
        Box::new(rows::failure_outcome(MeasurementFailure::Quarantined(
            "the adapter lock is poisoned".to_owned(),
        )))
    }

    fn ensure_healthy(&self, slot: &Slot) -> Result<(), Box<MeasurementOutcome>> {
        let Some(reason) = &slot.quarantined else {
            return Ok(());
        };
        tracing::warn!(
            adapter_id = self.id,
            generation = slot.generation,
            category = "quarantined",
            "browser adapter rejected a case in quarantine"
        );
        Err(Box::new(rows::failure_outcome(
            MeasurementFailure::Quarantined(reason.clone()),
        )))
    }

    pub(super) fn measurement_remaining_at(&self, started: Instant) -> Duration {
        let elapsed = self.support.clock.now().saturating_duration_since(started);
        self.config
            .case_budget
            .saturating_sub(elapsed)
            .saturating_sub(self.config.cleanup_budget)
    }

    fn acquire_lease(&self, generation: u64) -> Result<Lease, Box<MeasurementOutcome>> {
        tracing::debug!(adapter_id = self.id, generation, "browser lease requested");
        self.lease(generation).map_err(|failure| {
            tracing::warn!(
                adapter_id = self.id,
                generation,
                category = failure_category(&failure),
                "browser lease failed"
            );
            Box::new(rows::failure_outcome(failure))
        })
    }

    fn record_quarantine(&self, slot: &mut Slot, outcome: &MeasurementOutcome, generation: u64) {
        let Some(failure) = &outcome.cleanup else {
            return;
        };
        slot.quarantined = Some(failure.to_string());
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

    pub(super) fn record_outcome_metrics(&self, outcome: &MeasurementOutcome, started: Instant) {
        metrics::counter!(
            "gallus.browser.case.outcomes",
            "category" => outcome_category(outcome)
        )
        .increment(1);
        metrics::histogram!(
            "gallus.browser.case.duration_ms",
            "category" => outcome_category(outcome)
        )
        .record(trace::duration_millis_f64(
            self.support.clock.now().saturating_duration_since(started),
        ));
    }
}
