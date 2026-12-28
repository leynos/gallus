//! The Python `BrowserViewPool` resource scope.
//!
//! The pool owns the native `AgentBrowserAdapter`, resolves the executable and
//! scratch root at its constructor boundary, and releases the interpreter
//! during native work. Scratch-root lifecycle, path resolution and cancellation
//! live in their own modules; this file owns the exported Python class and its
//! resource-scope contract.

use std::sync::{Arc, Mutex, MutexGuard};

use gallus_core::agent_browser::{AgentBrowserAdapter, AgentBrowserConfig};
use pyo3::{prelude::*, types::PyAny};

use crate::{
    CaseResult,
    ConfigurationError,
    Contract,
    RunError,
    Scenario,
    UnsupportedFeature,
    Viewport,
    cancellation::{CheckOutcome, CheckRequest, interrupted, wait_for_case},
    clock::{SharedClock, SystemClock},
    paths::{resolve_pool_paths, which_agent_browser},
    pool_runs::{wait_for_dropped_runs, wait_for_runs},
    pool_state::PoolState,
    scratch::{ScratchEnvironment, ScratchRoot, SystemEnvironment},
};

/// A resource scope for one synchronous browser worker.
#[pyclass(name = "BrowserViewPool", module = "gallus")]
pub struct BrowserViewPool {
    adapter: Arc<AgentBrowserAdapter>,
    scratch: ScratchRoot,
    environment: Arc<dyn ScratchEnvironment>,
    /// Monotonic clock shared by the check wait and lifecycle logging.
    clock: SharedClock,
    /// Closed state and outstanding supervised runs, guarded together so the
    /// closed check and run registration are atomic.
    state: Mutex<PoolState>,
}

#[pymethods]
impl BrowserViewPool {
    /// Builds a pool for the Chromium backend and one worker.
    // @codescene(disable:"Excess Number of Function Arguments") PyO3 supplies the
    // implicit Python token; the keyword options are the documented public API.
    #[new]
    #[pyo3(signature = (engine = "chromium", workers = 1, executable_path = None, chrome_path = None, scratch_root = None))]
    fn new(
        py: Python<'_>,
        engine: &str,
        workers: u32,
        executable_path: Option<String>,
        chrome_path: Option<String>,
        scratch_root: Option<String>,
    ) -> PyResult<Self> {
        if engine != "chromium" {
            return Err(UnsupportedFeature::new_err(format!(
                "engine {engine:?} is not implemented; only chromium is admitted"
            )));
        }
        if workers != 1 {
            return Err(UnsupportedFeature::new_err(format!(
                "workers={workers} is not implemented; this slice admits one worker"
            )));
        }
        let environment: Arc<dyn ScratchEnvironment> = Arc::new(SystemEnvironment);
        let discovered = if executable_path.is_none() {
            which_agent_browser(py)?
        } else {
            None
        };
        Self::construct(
            environment,
            Arc::new(SystemClock),
            SuppliedPaths {
                executable: executable_path.or(discovered),
                chrome: chrome_path,
                scratch_root,
            },
        )
        .map_err(ConfigurationError::new_err)
    }

    /// Enters the resource scope.
    fn __enter__(slf: PyRef<'_, Self>) -> PyRef<'_, Self> { slf }

    /// Returns the scratch root this pool uses.
    #[getter]
    fn scratch_root(&self) -> String { self.scratch.path().display().to_string() }

    /// Leaves the resource scope and removes an owned scratch root.
    fn __exit__(
        &mut self,
        _exception_type: Option<&Bound<'_, PyAny>>,
        _exception_value: Option<&Bound<'_, PyAny>>,
        _traceback: Option<&Bound<'_, PyAny>>,
    ) -> PyResult<bool> {
        // PyO3 only needs the token for detaching; `Python::attach` reuses the
        // active interpreter, keeping the protocol signature to its three
        // mandated exception arguments.
        Python::attach(|py| self.close(py))?;
        Ok(false)
    }

    /// Removes an owned scratch root explicitly, after waiting for every
    /// outstanding case supervisor to finish its verified cleanup. The pool is
    /// closed even when removal fails, so a half-removed root is never
    /// re-adopted; ownership stays set so a caller can retry `close`. If an
    /// outstanding case's cleanup could not be verified, the scratch root is
    /// retained and `RunError` is raised; repeated `close` calls keep
    /// reporting that unverified cleanup without removing the root.
    fn close(&mut self, py: Python<'_>) -> PyResult<()> {
        let runs = lock_state(&self.state).begin_close();
        let clock = Arc::clone(&self.clock);
        // Wait for the supervisors with the GIL released so their cleanup can
        // proceed without deadlocking any Python thread that needs the GIL.
        // The state keeps its run handles until the wait completes, so a
        // telemetry panic leaves ownership for a retry to finish waiting.
        let unverified = py.detach(|| {
            wait_for_runs(&runs, "close", clock.as_ref(), |detail| {
                lock_state(&self.state).record_unverified_cleanup(detail);
            })
        });
        lock_state(&self.state).complete_close();
        self.finish_close(unverified)
            .map_err(|error| RunError::new_err(format!("cannot remove the scratch root: {error}")))
    }

    /// Checks one scenario against one contract at one viewport.
    ///
    /// Runs one case on the native supervisor and waits for its result up to
    /// the whole-case budget. A Python interrupt cancels the case and raises
    /// `RunCancelled` promptly with the latest validated partial report; cleanup
    /// continues in native code and `close` waits for it before removing an
    /// owned scratch root. If the budget expires first, the returned result
    /// reports pending cleanup while the supervisor retains ownership.
    ///
    /// # Returns
    ///
    /// The case result, including any later cleanup failure.
    ///
    /// # Errors
    ///
    /// Raises `RunError` for a closed pool, and `RunCancelled` with any partial
    /// report when the wait is interrupted.
    // @codescene(disable:"Excess Number of Function Arguments") PyO3 supplies the
    // implicit Python token; scenario, contract and viewport are the public API.
    #[pyo3(signature = (scenario, contract, viewport))]
    fn check(
        &self,
        py: Python<'_>,
        scenario: PyRef<'_, Scenario>,
        contract: PyRef<'_, Contract>,
        viewport: PyRef<'_, Viewport>,
    ) -> PyResult<CaseResult> {
        // Start the caller allowance before dispatch and registration so both
        // count against the whole-case budget.
        let started = self.clock.now();
        let run = {
            let mut state = lock_state(&self.state);
            // A closed pool must not run a case: its scratch root is gone, and
            // a fresh lease would recreate it as if the scope were still open.
            if state.is_closed() {
                tracing::info!(
                    operation = "check",
                    category = "pool_closed",
                    "python width check rejected because the pool is closed"
                );
                return Err(RunError::new_err("the pool is closed"));
            }
            let request = CheckRequest {
                adapter: Arc::clone(&self.adapter),
                scenario: scenario.inner.clone(),
                contract: contract.inner.clone(),
                viewport: viewport.inner,
            };
            let run = request.start(started);
            state.register(run.clone());
            run
        };
        match wait_for_case(py, &run, started, self.clock.as_ref()) {
            CheckOutcome::Finished(result) => Ok(CaseResult { inner: result }),
            CheckOutcome::Interrupted { signal, report } => Err(interrupted(py, signal, report)),
        }
    }
}

impl Drop for BrowserViewPool {
    fn drop(&mut self) {
        // Dropping the pool must not leave supervisors writing into a scratch
        // root that may be removed; wait for every outstanding run to finish
        // its verified cleanup. PyO3 may call this destructor while attached to
        // Python, so detach around the wait; a Rust-only drop with no attached
        // interpreter still waits directly.
        let (runs, recorded_unverified) = {
            let mut state = lock_state(&self.state);
            let runs = state.drain();
            let recorded = state.unverified_cleanup().map(str::to_owned);
            (runs, recorded)
        };
        let clock = Arc::clone(&self.clock);
        let mut waited = None;
        let attached = Python::try_attach(|py| {
            waited = py.detach(|| wait_for_dropped_runs(&runs, "drop", clock.as_ref()));
        });
        if attached.is_none() {
            waited = wait_for_dropped_runs(&runs, "drop", clock.as_ref());
        }
        if waited.or(recorded_unverified).is_some() {
            tracing::warn!(
                operation = "drop",
                category = "unverified_cleanup",
                "dropping browser pool with unverified cleanup; retaining the scratch root"
            );
        }
    }
}

fn lock_state(state: &Mutex<PoolState>) -> MutexGuard<'_, PoolState> {
    state
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

impl BrowserViewPool {
    /// Records any awaited unverified cleanup, refuses root removal while one
    /// is retained, and otherwise removes an owned scratch root.
    fn finish_close(&mut self, unverified: Option<String>) -> Result<(), String> {
        if let Some(detail) = unverified {
            lock_state(&self.state).record_unverified_cleanup(detail);
        }
        let unverified = lock_state(&self.state)
            .unverified_cleanup()
            .map(str::to_owned);
        if let Some(detail) = unverified {
            return Err(format!("browser cleanup was not verified: {detail}"));
        }
        self.scratch.close(self.environment.as_ref())
    }

    /// Builds one pool from resolved paths and an injected environment.
    fn construct(
        environment: Arc<dyn ScratchEnvironment>,
        clock: SharedClock,
        supplied: SuppliedPaths,
    ) -> Result<Self, String> {
        Self::construct_with_config(environment, clock, supplied, |_| {})
    }

    /// Builds one pool and lets the caller adjust the resolved configuration.
    fn construct_with_config(
        environment: Arc<dyn ScratchEnvironment>,
        clock: SharedClock,
        supplied: SuppliedPaths,
        configure: impl FnOnce(&mut AgentBrowserConfig),
    ) -> Result<Self, String> {
        let paths = resolve_pool_paths(
            supplied.executable,
            supplied.chrome,
            supplied.scratch_root,
            || environment.current_dir(),
        )?;
        let scratch = ScratchRoot::create(paths.scratch_root, environment.as_ref())?;
        let mut config = AgentBrowserConfig::new(paths.executable, scratch.path().to_path_buf());
        if let Some(chrome) = paths.chrome {
            config = config.with_chrome(chrome);
        }
        configure(&mut config);
        Ok(Self {
            adapter: Arc::new(AgentBrowserAdapter::new(config)),
            scratch,
            environment,
            clock,
            state: Mutex::new(PoolState::default()),
        })
    }
}

/// The path options supplied to the pool constructor.
struct SuppliedPaths {
    executable: Option<String>,
    chrome: Option<String>,
    scratch_root: Option<String>,
}

#[cfg(test)]
#[path = "pool_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "pool_panic_support.rs"]
mod panic_support;

#[cfg(test)]
#[path = "pool_stranger_guard.rs"]
mod stranger_guard;

#[cfg(test)]
#[path = "pool_panic_tests.rs"]
mod panic_tests;

#[cfg(test)]
#[path = "pool_close_panic_tests.rs"]
mod close_panic_tests;

#[cfg(test)]
#[path = "pool_drop_panic_tests.rs"]
mod drop_panic_tests;

#[cfg(test)]
#[path = "pool_expiry_support.rs"]
mod expiry_support;

#[cfg(test)]
#[path = "pool_expiry_tests.rs"]
mod expiry_tests;
