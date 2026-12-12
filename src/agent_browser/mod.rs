//! The agent-browser process adapter.
//!
//! One case owns one unique session, namespace, home directory, daemon, and
//! browser process tree. The adapter sends a single `batch --json --bail`
//! request, verifies every echoed command and response, performs a read-only
//! probe pass, and closes the session within the cleanup budget. A cleanup
//! failure quarantines the adapter so a later case cannot reuse uncertain
//! state. JSON, process handles, and session names stay outside the domain.

mod cleanup;
mod lease;
mod process;
mod protocol;
mod rows;
#[cfg(test)]
mod width_driver;

use std::{
    ffi::OsString,
    path::PathBuf,
    sync::{
        Arc,
        Mutex,
        TryLockError,
        atomic::{AtomicU64, Ordering},
    },
    time::Duration,
};

use cap_std::{ambient_authority, fs::Dir};

static NEXT_ADAPTER: AtomicU64 = AtomicU64::new(0);
use cleanup::{ProcessTable, SystemProcessTable};
use lease::{Lease, environment};
use process::{ProcessRunner, ProcessSpec, SystemRunner};
use protocol::CommandArgs;

use crate::case::{
    CaseRequest,
    Dpr,
    Measurement,
    MeasurementFailure,
    MeasurementOutcome,
    MeasurementPort,
};

const VIEWPORT_SCRIPT: &str =
    "[window.innerWidth, window.innerHeight, window.devicePixelRatio, window.scrollX, \
     window.scrollY, document.documentElement.clientWidth, document.documentElement.clientHeight]";
const TWO_FRAMES_SCRIPT: &str = "(async () => { await new Promise((resolve) => \
                                 requestAnimationFrame(resolve)); await new Promise((resolve) => \
                                 requestAnimationFrame(resolve)); return true; })()";
const STORAGE_SCRIPT: &str = "localStorage.getItem('gallus-sentinel')";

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
    /// The measurement deadline, including readiness.
    pub measurement_budget: Duration,
    /// The cleanup deadline.
    pub cleanup_budget: Duration,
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
    /// a 25-second measurement budget, a 5-second cleanup budget, a 15-second
    /// readiness budget, no pinned browser, and no browser launch.
    #[must_use]
    pub fn new(executable: PathBuf, scratch_root: PathBuf) -> Self {
        Self {
            executable,
            chrome: None,
            scratch_root,
            runtime_root: std::env::temp_dir(),
            measurement_budget: Duration::from_secs(25),
            cleanup_budget: Duration::from_secs(5),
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

/// An adapter that measures one fresh case at a time.
pub struct AgentBrowserAdapter {
    runner: Arc<dyn ProcessRunner>,
    processes: Arc<dyn ProcessTable>,
    config: AgentBrowserConfig,
    slot: Mutex<Slot>,
    id: u64,
    serial: AtomicU64,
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
        Self::with_runner(config, Arc::new(SystemRunner))
    }

    /// Builds an adapter with an injected process runner and process table.
    #[must_use]
    pub(crate) fn with_runner(config: AgentBrowserConfig, runner: Arc<dyn ProcessRunner>) -> Self {
        Self::with_runner_and_processes(config, runner, Arc::new(SystemProcessTable))
    }

    /// Builds an adapter with all process-facing dependencies injected.
    #[must_use]
    pub(crate) fn with_runner_and_processes(
        config: AgentBrowserConfig,
        runner: Arc<dyn ProcessRunner>,
        processes: Arc<dyn ProcessTable>,
    ) -> Self {
        Self {
            runner,
            processes,
            config,
            slot: Mutex::new(Slot::default()),
            id: NEXT_ADAPTER.fetch_add(1, Ordering::Relaxed),
            serial: AtomicU64::new(0),
        }
    }
}

impl MeasurementPort for AgentBrowserAdapter {
    fn measure(&self, request: &CaseRequest<'_>) -> MeasurementOutcome {
        let mut slot = match self.slot.try_lock() {
            Ok(guard) => guard,
            Err(TryLockError::WouldBlock) => {
                return rows::failure_outcome(MeasurementFailure::Busy);
            }
            Err(TryLockError::Poisoned(_)) => {
                return rows::failure_outcome(MeasurementFailure::Quarantined(
                    "the adapter lock is poisoned".to_owned(),
                ));
            }
        };
        if let Some(reason) = &slot.quarantined {
            return rows::failure_outcome(MeasurementFailure::Quarantined(reason.clone()));
        }
        slot.generation = slot.generation.saturating_add(1);
        let generation = slot.generation;
        let lease = match self.lease(generation) {
            Ok(lease) => lease,
            Err(failure) => return rows::failure_outcome(failure),
        };
        let measured = self.execute(&lease, request);
        let cleanup = self.cleanup(&lease);
        let outcome = rows::assemble(measured, cleanup, &lease);
        if let Some(failure) = &outcome.cleanup {
            slot.quarantined = Some(failure.to_string());
        }
        outcome
    }
}

impl AgentBrowserAdapter {
    fn execute(
        &self,
        lease: &Lease,
        request: &CaseRequest<'_>,
    ) -> Result<Measurement, MeasurementFailure> {
        let commands = self.commands(request)?;
        let arguments = self.arguments(lease);
        let input = serde_json::to_vec(&commands_as_json(&commands)).map_err(|error| {
            MeasurementFailure::Protocol(format!("cannot encode the batch request: {error}"))
        })?;
        if input.len() > protocol::MAX_BATCH_BYTES {
            return Err(MeasurementFailure::Protocol(
                "the batch request exceeds its byte cap".to_owned(),
            ));
        }
        let spec = ProcessSpec {
            program: self.config.executable.clone(),
            arguments,
            environment: environment(lease),
            working_directory: Some(lease.base.clone()),
            stdin: input,
            deadline: self.config.measurement_budget,
        };
        let output = self.runner.run(&spec)?;
        let exit = output.status;
        let rows = protocol::parse(&output.stdout, &commands, exit, output.is_truncated)
            .map_err(|error| MeasurementFailure::Protocol(error.to_string()))?;
        let evidence = lease.evidence(exit);
        rows::measurement_from_rows(&rows, evidence)
    }

    fn commands(&self, request: &CaseRequest<'_>) -> Result<Vec<CommandArgs>, MeasurementFailure> {
        let viewport = request.viewport;
        let readiness = self.config.readiness_budget.as_millis().to_string();
        let commands = vec![
            command(&["open"])?,
            command(&[
                "set",
                "viewport",
                &viewport.width().to_string(),
                &viewport.height().to_string(),
                &dpr_text(viewport.dpr()),
            ])?,
            command(&["navigate", request.scenario.url().as_str()])?,
            command(&[
                "wait",
                request.scenario.ready_selector().as_str(),
                "--state",
                "visible",
                "--timeout",
                &readiness,
            ])?,
            command(&["eval", VIEWPORT_SCRIPT])?,
            command(&["get", "count", request.contract.selector().as_str()])?,
            command(&["is", "visible", request.contract.selector().as_str()])?,
            command(&["get", "box", request.contract.selector().as_str()])?,
            command(&["eval", TWO_FRAMES_SCRIPT])?,
            command(&["get", "box", request.contract.selector().as_str()])?,
            command(&["eval", VIEWPORT_SCRIPT])?,
            command(&["eval", STORAGE_SCRIPT])?,
        ];
        Ok(commands)
    }

    fn cleanup(&self, lease: &Lease) -> Option<MeasurementFailure> {
        let spec = ProcessSpec {
            program: self.config.executable.clone(),
            arguments: vec![
                OsString::from("--session"),
                OsString::from(&lease.session),
                OsString::from("--namespace"),
                OsString::from(&lease.namespace),
                OsString::from("close"),
            ],
            environment: environment(lease),
            working_directory: Some(lease.base.clone()),
            stdin: Vec::new(),
            deadline: self.config.cleanup_budget,
        };
        let close_failure = match self.runner.run(&spec) {
            Ok(output) if output.status == Some(0) => None,
            Ok(output) => Some(MeasurementFailure::Cleanup(format!(
                "close exited with status {:?}; diagnostics suppressed",
                output.status
            ))),
            Err(error) => Some(MeasurementFailure::Cleanup(error.to_string())),
        };
        let survivor_failure = self.inspect_survivors(&lease.namespace);
        let removal = Dir::open_ambient_dir(&self.config.scratch_root, ambient_authority())
            .and_then(|dir| dir.remove_dir_all(&lease.name))
            .map_err(|error| error.to_string());
        let runtime_removal = Dir::open_ambient_dir(&self.config.runtime_root, ambient_authority())
            .and_then(|dir| dir.remove_dir_all(&lease.runtime_name))
            .map_err(|error| error.to_string());
        let base = lease.base.display();
        let runtime = lease.runtime.display();
        close_failure
            .or(survivor_failure)
            .or_else(|| {
                removal.err().map(|error| {
                    MeasurementFailure::Cleanup(format!("cannot remove {base}: {error}"))
                })
            })
            .or_else(|| {
                runtime_removal.err().map(|error| {
                    MeasurementFailure::Cleanup(format!("cannot remove {runtime}: {error}"))
                })
            })
    }
}

fn command(arguments: &[&str]) -> Result<CommandArgs, MeasurementFailure> {
    CommandArgs::new(arguments.iter().map(|argument| (*argument).to_owned()))
        .map_err(|error| MeasurementFailure::Protocol(error.to_string()))
}

fn dpr_text(dpr: Dpr) -> String { dpr.to_string() }

fn commands_as_json(commands: &[CommandArgs]) -> Vec<Vec<String>> {
    commands
        .iter()
        .map(|command| command.as_slice().to_vec())
        .collect()
}

impl AgentBrowserAdapter {
    fn inspect_survivors(&self, namespace: &str) -> Option<MeasurementFailure> {
        let processes = match self.processes.survivors(namespace) {
            Ok(processes) => processes,
            Err(error) => {
                return Some(MeasurementFailure::Cleanup(format!(
                    "cannot inspect owned processes: {error}"
                )));
            }
        };
        if processes.is_empty() {
            return None;
        }
        self.processes.terminate(namespace, &processes);
        match self.processes.survivors(namespace) {
            Ok(remaining) if remaining.is_empty() => None,
            Ok(remaining) => Some(MeasurementFailure::Cleanup(format!(
                "{} owned processes survived close",
                remaining.len()
            ))),
            Err(error) => Some(MeasurementFailure::Cleanup(format!(
                "cannot re-inspect owned processes: {error}"
            ))),
        }
    }
}
