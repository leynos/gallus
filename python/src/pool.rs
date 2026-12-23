//! The Python `BrowserViewPool` resource scope.
//!
//! The pool owns the native `AgentBrowserAdapter`, resolves the executable and
//! scratch root at its constructor boundary, and releases the interpreter
//! during native work. Scratch-root lifecycle, path resolution and cancellation
//! live in their own modules; this file owns the exported Python class and its
//! resource-scope contract.

use std::sync::{Arc, Mutex, MutexGuard};

use gallus_core::agent_browser::{AgentBrowserAdapter, AgentBrowserConfig, CaseRun};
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
    clock::{Clock, SharedClock, SystemClock},
    paths::{resolve_pool_paths, which_agent_browser},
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
        py: Python<'_>,
        _exception_type: Option<&Bound<'_, PyAny>>,
        _exception_value: Option<&Bound<'_, PyAny>>,
        _traceback: Option<&Bound<'_, PyAny>>,
    ) -> PyResult<bool> {
        self.close(py)?;
        Ok(false)
    }

    /// Removes an owned scratch root explicitly, after waiting for every
    /// outstanding case supervisor to finish its verified cleanup. The pool is
    /// closed even when removal fails, so a half-removed root is never
    /// re-adopted; ownership stays set so a caller can retry `close`.
    fn close(&mut self, py: Python<'_>) -> PyResult<()> {
        let runs = lock_state(&self.state).close();
        let clock = Arc::clone(&self.clock);
        // Wait for the supervisors with the GIL released so their cleanup can
        // proceed without deadlocking any Python thread that needs the GIL.
        py.detach(|| wait_for_runs(runs, "close", clock.as_ref()));
        self.scratch
            .close(self.environment.as_ref())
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
            let run = request.start();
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
        let mut pending = Some(lock_state(&self.state).drain());
        let clock = Arc::clone(&self.clock);
        let attached = Python::try_attach(|py| {
            if let Some(runs) = pending.take() {
                py.detach(|| wait_for_runs(runs, "drop", clock.as_ref()));
            }
        });
        if attached.is_none()
            && let Some(runs) = pending.take()
        {
            wait_for_runs(runs, "drop", clock.as_ref());
        }
    }
}

/// Waits for every outstanding case supervisor, logging the bounded count and
/// elapsed wait for the given lifecycle operation.
fn wait_for_runs(runs: Vec<CaseRun>, operation: &'static str, clock: &dyn Clock) {
    let outstanding = runs.len();
    let started = clock.now();
    tracing::debug!(
        operation,
        outstanding_runs = outstanding,
        "waiting for outstanding browser cases"
    );
    for run in runs {
        drop(run.wait_completed());
    }
    let elapsed_ms = u64::try_from(clock.now().saturating_duration_since(started).as_millis())
        .unwrap_or(u64::MAX);
    if outstanding > 0 {
        tracing::info!(
            operation,
            outstanding_runs = outstanding,
            elapsed_ms,
            "finished waiting for outstanding browser cases"
        );
    } else {
        tracing::debug!(
            operation,
            outstanding_runs = outstanding,
            elapsed_ms,
            "finished waiting for outstanding browser cases"
        );
    }
}

fn lock_state(state: &Mutex<PoolState>) -> MutexGuard<'_, PoolState> {
    state
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

impl BrowserViewPool {
    /// Builds one pool from resolved paths and an injected environment.
    fn construct(
        environment: Arc<dyn ScratchEnvironment>,
        clock: SharedClock,
        supplied: SuppliedPaths,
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
mod tests {
    //! Tests for lazy working-directory resolution during pool construction.

    use std::{
        path::{Path, PathBuf},
        sync::{
            Arc,
            atomic::{AtomicBool, Ordering},
        },
    };

    use super::{BrowserViewPool, SuppliedPaths};
    use crate::{clock::SystemClock, scratch::ScratchEnvironment};

    /// An environment whose working directory no longer exists.
    struct MissingWorkingDirectory {
        current_dir_called: AtomicBool,
    }

    impl MissingWorkingDirectory {
        fn new() -> Self {
            Self {
                current_dir_called: AtomicBool::new(false),
            }
        }

        fn current_dir_called(&self) -> bool { self.current_dir_called.load(Ordering::Relaxed) }
    }

    impl ScratchEnvironment for MissingWorkingDirectory {
        fn current_dir(&self) -> Result<PathBuf, String> {
            self.current_dir_called.store(true, Ordering::Relaxed);
            Err("the working directory is gone".to_owned())
        }

        fn temp_dir(&self) -> PathBuf { PathBuf::from("/tmp") }

        fn process_id(&self) -> u32 { 4242 }

        fn claim_root(&self, _root: &Path) -> Result<(), String> { Ok(()) }

        fn create_root(&self, _root: &Path) -> Result<(), String> { Ok(()) }

        fn remove_root(&self, _root: &Path) -> Result<(), String> { Ok(()) }
    }

    #[test]
    fn absolute_paths_construct_a_pool_without_the_working_directory() {
        let environment = Arc::new(MissingWorkingDirectory::new());
        let pool = BrowserViewPool::construct(
            environment.clone(),
            std::sync::Arc::new(SystemClock),
            SuppliedPaths {
                executable: Some("/tools/agent-browser".to_owned()),
                chrome: Some("/browsers/chrome".to_owned()),
                scratch_root: Some("/scratch/pool".to_owned()),
            },
        )
        .expect("absolute paths must not require the working directory");
        assert_eq!(
            pool.scratch_root(),
            "/scratch/pool",
            "the absolute scratch root must be retained"
        );
        assert!(
            !environment.current_dir_called(),
            "absolute paths must not consult the working directory"
        );
    }

    #[test]
    fn a_relative_path_reports_a_missing_working_directory() {
        let environment = Arc::new(MissingWorkingDirectory::new());
        let Err(error) = BrowserViewPool::construct(
            environment.clone(),
            std::sync::Arc::new(SystemClock),
            SuppliedPaths {
                executable: Some("bin/agent-browser".to_owned()),
                chrome: None,
                scratch_root: None,
            },
        ) else {
            panic!("a relative executable must need the working directory");
        };
        assert!(
            error.contains("cannot resolve the working directory"),
            "the missing working directory must be reported: {error}"
        );
        assert!(
            environment.current_dir_called(),
            "a relative path must consult the working directory"
        );
    }
}
