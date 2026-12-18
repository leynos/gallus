//! The Python `BrowserViewPool` resource scope.
//!
//! The pool owns the native `AgentBrowserAdapter`, resolves the executable and
//! scratch root at its constructor boundary, and releases the interpreter
//! during native work. It exposes one synchronous worker to Python and maps the
//! core case result into the named exception surface in `result.rs`.

use std::{
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
    thread::{self, ScopedJoinHandle},
    time::Duration,
};

use cap_std::{ambient_authority, fs::Dir};
use gallus_core::{
    agent_browser::{AgentBrowserAdapter, AgentBrowserConfig},
    case::{
        CaseRequest,
        CaseResult as NativeResult,
        Scenario as NativeScenario,
        Viewport as NativeViewport,
        check,
    },
    contract::Contract as NativeContract,
};
use pyo3::{prelude::*, types::PyAny};

/// The interval between pending-signal polls while a case is outstanding.
const POLL_INTERVAL: Duration = Duration::from_millis(25);

use crate::{
    CaseResult,
    ConfigurationError,
    Contract,
    RunCancelled,
    RunError,
    Scenario,
    UnsupportedFeature,
    Viewport,
};

// Pools can be constructed concurrently in tests, so a process-wide counter
// keeps their temporary scratch names distinct. It carries no domain state.
static NEXT_POOL: AtomicU64 = AtomicU64::new(0);

/// A resource scope for one synchronous browser worker.
#[pyclass(name = "BrowserViewPool", module = "gallus")]
pub struct BrowserViewPool {
    adapter: Arc<AgentBrowserAdapter>,
    scratch: PathBuf,
    owns_scratch: bool,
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
        let executable = resolve_executable(py, executable_path)?;
        let (scratch, owns_scratch) = create_scratch_root(scratch_root)?;
        let mut config = AgentBrowserConfig::new(executable, scratch.clone());
        if let Some(chrome) = chrome_path {
            config = config.with_chrome(absolutize(PathBuf::from(chrome))?);
        }
        let adapter = Arc::new(AgentBrowserAdapter::new(config));
        Ok(Self {
            adapter,
            scratch,
            owns_scratch,
            is_closed: false,
        })
    }

    /// Enters the resource scope.
    fn __enter__(slf: PyRef<'_, Self>) -> PyRef<'_, Self> { slf }

    /// Returns the scratch root this pool uses.
    #[getter]
    fn scratch_root(&self) -> String { self.scratch.display().to_string() }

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
    /// removal fails, so a half-removed root is never re-adopted; `owns_scratch`
    /// stays set so a caller can retry `close`.
    fn close(&mut self) -> PyResult<()> {
        self.is_closed = true;
        self.remove_scratch()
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

/// The `Send` inputs of one case, moved onto the worker thread.
struct CheckRequest {
    adapter: Arc<AgentBrowserAdapter>,
    scenario: NativeScenario,
    contract: NativeContract,
    viewport: NativeViewport,
}

impl CheckRequest {
    fn run(self) -> NativeResult {
        let request = CaseRequest {
            contract: &self.contract,
            scenario: &self.scenario,
            viewport: self.viewport,
        };
        check(self.adapter.as_ref(), &request)
    }
}

/// Either a completed case or the pending signal of a cancelled one.
enum CheckOutcome {
    Finished(NativeResult),
    Interrupted {
        signal: PyErr,
        report: Option<NativeResult>,
    },
}

/// Runs a case on a worker thread while polling for a pending interrupt.
///
/// Python only observes a signal when it executes bytecode, so the poll happens
/// here rather than inside the detached case. The worker owns only `Send`
/// values: [`Python`] is `!Send` and stays on this thread, which holds the GIL
/// except during the bounded release that lets the worker proceed.
fn run_cancellable(py: Python<'_>, request: CheckRequest) -> CheckOutcome {
    thread::scope(|scope| {
        let worker = scope.spawn(move || request.run());
        poll_for_interrupt(py, worker)
    })
}

fn poll_for_interrupt(py: Python<'_>, worker: ScopedJoinHandle<'_, NativeResult>) -> CheckOutcome {
    loop {
        // The signal check needs the GIL on the interpreter thread; the sleep
        // releases it so other Python threads (including a concurrent `check`
        // that must be rejected as busy) run while the native worker proceeds.
        if let Err(signal) = py.check_signals() {
            return interrupted_outcome(py, signal, worker);
        }
        if worker.is_finished() {
            return CheckOutcome::Finished(join_for_result(worker));
        }
        py.detach(|| thread::sleep(POLL_INTERVAL));
    }
}

fn interrupted_outcome(
    py: Python<'_>,
    signal: PyErr,
    worker: ScopedJoinHandle<'_, NativeResult>,
) -> CheckOutcome {
    // An interrupt cannot stop native work already in flight. Returning early
    // would hand the slot back while its browser tree might still be live, so
    // the wait here is deliberate: the case owns a best-effort 30-second budget
    // with a 5-second cleanup reserve, its cleanup only releases the slot after
    // a verified scan, and synchronous termination or recursive directory
    // removal can start after or overrun the deadline (the accepted residual in
    // issue #25). The pending signal is preserved across the wait; the join
    // releases the GIL so other Python threads are not blocked for the budget.
    let report = py.detach(|| join_for_result(worker));
    CheckOutcome::Interrupted {
        signal,
        report: Some(report),
    }
}

fn join_for_result(worker: ScopedJoinHandle<'_, NativeResult>) -> NativeResult {
    match worker.join() {
        Ok(result) => result,
        Err(panic) => std::panic::resume_unwind(panic),
    }
}

/// Builds the exported error for a cancelled case, keeping any partial report.
///
/// `poll_for_interrupt` only reaches this path when `check_signals` reported a
/// pending signal, so a keyboard interrupt is surfaced as the module's
/// `RunCancelled` type, which carries the partial report. Any other exception
/// (a `SystemExit`, or a handler that raised something else) is returned
/// unchanged so its type and message are preserved.
fn interrupted(py: Python<'_>, signal: PyErr, report: Option<NativeResult>) -> PyErr {
    // Only a keyboard interrupt is the cancellation this module promises to
    // report; any other pending exception is the caller's to see, not ours to
    // replace.
    let is_keyboard_interrupt = signal.is_instance_of::<pyo3::exceptions::PyKeyboardInterrupt>(py);
    let error = if is_keyboard_interrupt {
        RunCancelled::new_err("the width check was interrupted")
    } else {
        signal
    };
    let Some(report) = report else {
        return error;
    };
    if let Ok(report) = Py::new(py, CaseResult { inner: report }) {
        drop(error.value(py).setattr("report", report));
    }
    error
}

impl BrowserViewPool {
    fn remove_scratch(&mut self) -> Result<(), String> {
        if !self.owns_scratch {
            return Ok(());
        }
        let Some(parent) = self.scratch.parent() else {
            return Err("the scratch root has no parent".to_owned());
        };
        let Some(name) = self.scratch.file_name().and_then(|name| name.to_str()) else {
            return Err("the scratch root name is not UTF-8".to_owned());
        };
        let directory = Dir::open_ambient_dir(parent, ambient_authority())
            .map_err(|error| format!("cannot open {}: {error}", parent.display()))?;
        match directory.remove_dir_all(name) {
            Ok(()) => {
                self.owns_scratch = false;
                Ok(())
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                self.owns_scratch = false;
                Ok(())
            }
            Err(error) => Err(format!("cannot remove {}: {error}", self.scratch.display())),
        }
    }
}

impl Drop for BrowserViewPool {
    fn drop(&mut self) {
        if self.owns_scratch {
            tracing::warn!(
                category = "cleanup",
                "owned scratch root remains; leave the scope or call close explicitly"
            );
        }
    }
}

fn resolve_executable(py: Python<'_>, given: Option<String>) -> PyResult<PathBuf> {
    if let Some(path) = given {
        // A caller-supplied path is made absolute against the process working
        // directory (the caller's), never left relative: the adapter runs each
        // case with `current_dir` set to the case directory, so a relative path
        // would resolve beneath it and the executable would appear missing.
        return absolutize(PathBuf::from(path));
    }
    let found = py
        .import("shutil")?
        .call_method1("which", ("agent-browser",))?;
    if found.is_none() {
        return Err(ConfigurationError::new_err(
            "agent-browser is not on PATH; install it or pass executable_path",
        ));
    }
    absolutize(PathBuf::from(found.extract::<String>()?))
}

/// Returns `path` as an absolute path resolved against the current directory;
/// an already-absolute path is unchanged, and failure is a configuration error.
fn absolutize(path: PathBuf) -> PyResult<PathBuf> {
    if path.is_absolute() {
        return Ok(path);
    }
    std::env::current_dir()
        .map(|base| base.join(&path))
        .map_err(|error| {
            ConfigurationError::new_err(format!(
                "cannot resolve {} against the working directory: {error}",
                path.display()
            ))
        })
}

/// Claims a generated scratch name exclusively, refusing a pre-existing root.
fn claim_exclusive_scratch(root: &Path) -> PyResult<()> {
    let Some(parent) = root.parent() else {
        return Err(ConfigurationError::new_err(
            "the scratch root has no parent",
        ));
    };
    let Some(name) = root.file_name().and_then(|name| name.to_str()) else {
        return Err(ConfigurationError::new_err(
            "the scratch root name is not UTF-8",
        ));
    };
    Dir::create_ambient_dir_all(parent, ambient_authority()).map_err(|error| {
        ConfigurationError::new_err(format!("cannot create {}: {error}", parent.display()))
    })?;
    let directory = Dir::open_ambient_dir(parent, ambient_authority()).map_err(|error| {
        ConfigurationError::new_err(format!("cannot open {}: {error}", parent.display()))
    })?;
    // `create_dir` fails with `AlreadyExists` rather than adopting existing
    // contents, so a collision can never delete another process's files.
    directory.create_dir(name).map_err(|error| {
        ConfigurationError::new_err(format!(
            "cannot claim the exclusive scratch root {}: {error}",
            root.display()
        ))
    })
}

fn create_scratch_root(given: Option<String>) -> PyResult<(PathBuf, bool)> {
    let (root, owned) = given.map_or_else(
        || {
            let serial = NEXT_POOL.fetch_add(1, Ordering::Relaxed);
            (
                std::env::temp_dir().join(format!("gallus-python-{}-{serial}", std::process::id())),
                true,
            )
        },
        |path| (PathBuf::from(path), false),
    );
    if owned {
        claim_exclusive_scratch(&root)?;
    } else {
        Dir::create_ambient_dir_all(&root, ambient_authority()).map_err(|error| {
            ConfigurationError::new_err(format!("cannot create {}: {error}", root.display()))
        })?;
    }
    Ok((root, owned))
}
