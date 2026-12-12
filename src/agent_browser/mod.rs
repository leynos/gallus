//! The agent-browser process adapter.
//!
//! One case owns one unique session, namespace, home directory, daemon, and
//! browser process tree. The adapter sends a single `batch --json --bail`
//! request, verifies every echoed command and response, performs a read-only
//! probe pass, and closes the session within the cleanup budget. A cleanup
//! failure quarantines the adapter so a later case cannot reuse uncertain
//! state. JSON, process handles, and session names stay outside the domain.

mod cleanup;
mod process;
mod protocol;
mod rows;
#[cfg(test)]
mod width_driver;

use std::{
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
use process::{ProcessRunner, ProcessSpec, SystemRunner};
use protocol::CommandArgs;

use crate::case::{
    CaseRequest,
    Dpr,
    Measurement,
    MeasurementFailure,
    MeasurementOutcome,
    MeasurementPort,
    SessionEvidence,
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
    /// The measurement deadline, including readiness.
    pub measurement_budget: Duration,
    /// The cleanup deadline.
    pub cleanup_budget: Duration,
    /// The readiness wait passed to the `wait` command.
    pub readiness_budget: Duration,
}

impl AgentBrowserConfig {
    /// Builds a configuration with the slice's finite budgets.
    #[must_use]
    pub const fn new(executable: PathBuf, scratch_root: PathBuf) -> Self {
        Self {
            executable,
            chrome: None,
            scratch_root,
            measurement_budget: Duration::from_secs(25),
            cleanup_budget: Duration::from_secs(5),
            readiness_budget: Duration::from_secs(15),
        }
    }

    /// Selects a pinned browser executable.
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
    config: AgentBrowserConfig,
    slot: Mutex<Slot>,
    id: u64,
    serial: AtomicU64,
}

impl AgentBrowserAdapter {
    /// Builds an adapter that launches real processes.
    #[must_use]
    pub fn new(config: AgentBrowserConfig) -> Self {
        Self::with_runner(config, Arc::new(SystemRunner))
    }

    /// Builds an adapter with an injected process runner.
    #[must_use]
    pub(crate) fn with_runner(config: AgentBrowserConfig, runner: Arc<dyn ProcessRunner>) -> Self {
        Self {
            runner,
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

/// The owned identities of one case.
struct Lease {
    session: String,
    namespace: String,
    name: String,
    base: PathBuf,
    home: PathBuf,
    runtime: PathBuf,
    runtime_name: String,
    generation: u64,
}

impl Lease {
    fn evidence(&self, batch_exit: Option<i32>) -> SessionEvidence {
        SessionEvidence {
            session: self.session.clone(),
            namespace: self.namespace.clone(),
            generation: self.generation,
            batch_exit,
        }
    }
}

impl AgentBrowserAdapter {
    fn lease(&self, generation: u64) -> Result<Lease, MeasurementFailure> {
        let serial = self.serial.fetch_add(1, Ordering::Relaxed);
        let unique = format!("{}-{}-{generation}-{serial}", std::process::id(), self.id);
        let session = format!("gallus-{unique}");
        let namespace = format!("gallus-{unique}");
        let name = format!("case-{unique}");
        let base = self.config.scratch_root.join(&name);
        let home = base.join("home");
        // agent-browser limits a session socket path to 103 bytes. The case
        // scratch directory under the worktree is far too long, so the daemon
        // socket lives in a short, owned directory under the system temporary
        // directory.
        let runtime_name = format!("gallus-{unique}");
        let runtime = std::env::temp_dir().join(&runtime_name);
        for directory in [&base, &home, &runtime] {
            Dir::create_ambient_dir_all(directory, ambient_authority()).map_err(|error| {
                MeasurementFailure::Unavailable(format!(
                    "cannot create {}: {error}",
                    directory.display()
                ))
            })?;
        }
        Ok(Lease {
            session,
            namespace,
            name,
            base,
            home,
            runtime,
            runtime_name,
            generation,
        })
    }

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

    fn arguments(&self, lease: &Lease) -> Vec<String> {
        let mut arguments = vec![
            "--session".to_owned(),
            lease.session.clone(),
            "--namespace".to_owned(),
            lease.namespace.clone(),
            "--no-auto-connect".to_owned(),
        ];
        if let Some(chrome) = &self.config.chrome {
            arguments.push("--executable-path".to_owned());
            arguments.push(chrome.display().to_string());
        }
        arguments.extend(["batch".to_owned(), "--json".to_owned(), "--bail".to_owned()]);
        arguments
    }

    fn cleanup(&self, lease: &Lease) -> Option<MeasurementFailure> {
        let spec = ProcessSpec {
            program: self.config.executable.clone(),
            arguments: vec![
                "--session".to_owned(),
                lease.session.clone(),
                "--namespace".to_owned(),
                lease.namespace.clone(),
                "close".to_owned(),
            ],
            environment: environment(lease),
            working_directory: Some(lease.base.clone()),
            stdin: Vec::new(),
            deadline: self.config.cleanup_budget,
        };
        let close_failure = match self.runner.run(&spec) {
            Ok(output) if output.status == Some(0) => None,
            Ok(output) => Some(MeasurementFailure::Cleanup(format!(
                "close exited with {:?}: {}",
                output.status,
                String::from_utf8_lossy(&output.stderr).trim()
            ))),
            Err(error) => Some(MeasurementFailure::Cleanup(error.to_string())),
        };
        let survivors = cleanup::survivors(&lease.namespace);
        if !survivors.is_empty() {
            cleanup::terminate(&lease.namespace, &survivors);
        }
        let remaining = cleanup::survivors(&lease.namespace);
        let removal = Dir::open_ambient_dir(&self.config.scratch_root, ambient_authority())
            .and_then(|dir| dir.remove_dir_all(&lease.name))
            .map_err(|error| error.to_string());
        let runtime_removal = Dir::open_ambient_dir(std::env::temp_dir(), ambient_authority())
            .and_then(|dir| dir.remove_dir_all(&lease.runtime_name))
            .map_err(|error| error.to_string());
        let base = lease.base.display();
        let runtime = lease.runtime.display();
        close_failure
            .or_else(|| {
                (!remaining.is_empty()).then(|| {
                    MeasurementFailure::Cleanup(format!(
                        "{} owned processes survived close",
                        remaining.len()
                    ))
                })
            })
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

fn environment(lease: &Lease) -> Vec<(String, String)> {
    let runtime = lease.runtime.display().to_string();
    vec![
        ("HOME".to_owned(), lease.home.display().to_string()),
        ("TMPDIR".to_owned(), lease.runtime.display().to_string()),
        ("XDG_RUNTIME_DIR".to_owned(), runtime.clone()),
        ("AGENT_BROWSER_SOCKET_DIR".to_owned(), runtime),
        ("PATH".to_owned(), "/usr/bin:/bin".to_owned()),
    ]
}
