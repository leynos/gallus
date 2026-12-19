//! The Python `BrowserViewPool` resource scope.
//!
//! The pool owns the native `AgentBrowserAdapter`, resolves the executable and
//! scratch root at its constructor boundary, and releases the interpreter
//! during native work. Scratch-root lifecycle, path resolution and cancellation
//! live in their own modules; this file owns the exported Python class and its
//! resource-scope contract.

use std::{path::PathBuf, sync::Arc};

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
    cancellation::{CheckOutcome, CheckRequest, interrupted, run_cancellable},
    paths::{absolutize_against, resolve_executable, resolve_scratch_root, which_agent_browser},
    scratch::{ScratchEnvironment, ScratchRoot, SystemEnvironment},
};

/// A resource scope for one synchronous browser worker.
#[pyclass(name = "BrowserViewPool", module = "gallus")]
pub struct BrowserViewPool {
    adapter: Arc<AgentBrowserAdapter>,
    scratch: ScratchRoot,
    environment: Arc<dyn ScratchEnvironment>,
    /// Set by `close`, so a later check fails instead of recreating scratch state.
    is_closed: bool,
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
        let current_dir = environment.current_dir().map_err(|error| {
            ConfigurationError::new_err(format!("cannot resolve the working directory: {error}"))
        })?;
        let discovered = if executable_path.is_none() {
            which_agent_browser(py)?
        } else {
            None
        };
        let executable = resolve_executable(executable_path.or(discovered), &current_dir)
            .map_err(ConfigurationError::new_err)?;
        let scratch_root = resolve_scratch_root(scratch_root, &current_dir)
            .map_err(ConfigurationError::new_err)?;
        let scratch = ScratchRoot::create(scratch_root, environment.as_ref())
            .map_err(ConfigurationError::new_err)?;
        let mut config = AgentBrowserConfig::new(executable, scratch.path().to_path_buf());
        if let Some(chrome) = chrome_path {
            config = config.with_chrome(absolutize_against(PathBuf::from(chrome), &current_dir));
        }
        let adapter = Arc::new(AgentBrowserAdapter::new(config));
        Ok(Self {
            adapter,
            scratch,
            environment,
            is_closed: false,
        })
    }

    /// Enters the resource scope.
    fn __enter__(slf: PyRef<'_, Self>) -> PyRef<'_, Self> { slf }

    /// Returns the scratch root this pool uses.
    #[getter]
    fn scratch_root(&self) -> String { self.scratch.path().display().to_string() }

    /// Leaves the resource scope and removes an owned scratch root.
    #[pyo3(signature = (_exception_type, _exception_value, _traceback))]
    fn __exit__(
        &mut self,
        _exception_type: Option<&Bound<'_, PyAny>>,
        _exception_value: Option<&Bound<'_, PyAny>>,
        _traceback: Option<&Bound<'_, PyAny>>,
    ) -> PyResult<bool> {
        self.close()?;
        Ok(false)
    }

    /// Removes an owned scratch root explicitly. The pool is closed even when
    /// removal fails, so a half-removed root is never re-adopted; ownership
    /// stays set so a caller can retry `close`.
    fn close(&mut self) -> PyResult<()> {
        self.is_closed = true;
        self.scratch
            .close(self.environment.as_ref())
            .map_err(|error| RunError::new_err(format!("cannot remove the scratch root: {error}")))
    }

    /// Checks one scenario against one contract at one viewport.
    ///
    /// Runs one case: launches browser processes, writes per-case directories,
    /// and blocks until the best-effort case run (including cleanup and
    /// recursive directory removal) completes; cleanup can start late or
    /// overrun. A Python interrupt waits for the same shutdown path.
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
        // A closed pool must not run a case: its scratch root is gone, and a
        // fresh lease would recreate it as if the scope were still open.
        if self.is_closed {
            return Err(RunError::new_err("the pool is closed"));
        }
        let request = CheckRequest {
            adapter: Arc::clone(&self.adapter),
            scenario: scenario.inner.clone(),
            contract: contract.inner.clone(),
            viewport: viewport.inner,
        };
        match run_cancellable(py, request) {
            CheckOutcome::Finished(result) => Ok(CaseResult { inner: result }),
            CheckOutcome::Interrupted { signal, report } => Err(interrupted(py, signal, report)),
        }
    }
}
