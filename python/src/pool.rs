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
};

use cap_std::{ambient_authority, fs::Dir};
use gallus_core::{
    agent_browser::{AgentBrowserAdapter, AgentBrowserConfig},
    case::{CaseRequest, check},
};
use pyo3::{exceptions::PyKeyboardInterrupt, prelude::*, types::PyAny};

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
            config = config.with_chrome(PathBuf::from(chrome));
        }
        let adapter = Arc::new(AgentBrowserAdapter::new(config));
        Ok(Self {
            adapter,
            scratch,
            owns_scratch,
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

    /// Removes an owned scratch root explicitly.
    fn close(&mut self) -> PyResult<()> {
        self.remove_scratch()
            .map_err(|error| RunError::new_err(format!("cannot remove the scratch root: {error}")))
    }

    /// Checks one scenario against one contract at one viewport.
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
        let scenario = scenario.inner.clone();
        let contract = contract.inner.clone();
        let viewport = viewport.inner;
        let adapter = Arc::clone(&self.adapter);
        let result = py.detach(move || {
            let request = CaseRequest {
                contract: &contract,
                scenario: &scenario,
                viewport,
            };
            check(adapter.as_ref(), &request)
        });
        match py.check_signals() {
            Ok(()) => Ok(CaseResult { inner: result }),
            Err(signal) if signal.is_instance_of::<PyKeyboardInterrupt>(py) => {
                let wrapped = CaseResult { inner: result };
                let error = RunCancelled::new_err("the width check was interrupted");
                if let Ok(report) = Py::new(py, wrapped.clone()) {
                    drop(error.value(py).setattr("report", report));
                }
                Err(error)
            }
            Err(signal) => Err(signal),
        }
    }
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
        return Ok(PathBuf::from(path));
    }
    let found = py
        .import("shutil")?
        .call_method1("which", ("agent-browser",))?;
    if found.is_none() {
        return Err(ConfigurationError::new_err(
            "agent-browser is not on PATH; install it or pass executable_path",
        ));
    }
    Ok(PathBuf::from(found.extract::<String>()?))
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
