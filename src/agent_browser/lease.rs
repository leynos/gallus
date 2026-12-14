//! Owned lease identities for one browser case.
//!
//! A lease owns the case's scratch directory, private home, short socket
//! directory, session name, and namespace. Creation is exclusive: each
//! directory is created rather than reused, and a later acquisition failure
//! releases the directories the current lease already acquired.

use std::{ffi::OsString, path::PathBuf, sync::atomic::Ordering};

use cap_std::{ambient_authority, fs::Dir};

use super::AgentBrowserAdapter;
use crate::case::{MeasurementFailure, SessionEvidence};

/// The owned identities of one case.
#[derive(Debug)]
pub(super) struct Lease {
    pub(super) session: String,
    pub(super) namespace: String,
    pub(super) name: String,
    pub(super) base: PathBuf,
    pub(super) home: PathBuf,
    pub(super) browser: PathBuf,
    pub(super) runtime: PathBuf,
    pub(super) runtime_name: String,
    pub(super) generation: u64,
}

impl Lease {
    pub(super) fn evidence(&self, batch_exit: Option<i32>) -> SessionEvidence {
        SessionEvidence {
            session: self.session.clone(),
            namespace: self.namespace.clone(),
            generation: self.generation,
            batch_exit,
        }
    }
}

impl AgentBrowserAdapter {
    pub(super) fn lease(&self, generation: u64) -> Result<Lease, MeasurementFailure> {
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
        let runtime = self.config.runtime_root.join(&runtime_name);
        let scratch = open_shared_root(&self.config.scratch_root)?;
        scratch.create_dir(&name).map_err(|error| {
            MeasurementFailure::Unavailable(format!(
                "cannot create the exclusive case directory {name}: {error}"
            ))
        })?;
        let base_dir = match scratch.open_dir(&name) {
            Ok(directory) => directory,
            Err(error) => {
                let rollback = self
                    .support
                    .directories
                    .remove(&self.config.scratch_root, &name);
                return Err(rollback_failure(
                    format!("cannot open {name}: {error}"),
                    &name,
                    rollback,
                ));
            }
        };
        if let Err(error) = base_dir.create_dir("home") {
            let rollback = self
                .support
                .directories
                .remove(&self.config.scratch_root, &name);
            return Err(rollback_failure(
                format!("cannot create the case home: {error}"),
                &name,
                rollback,
            ));
        }
        let browser = self.config.browser_root.join(&name);
        if let Err(error) = create_exclusive_dir(&self.config.browser_root, &name) {
            let rollback = self
                .support
                .directories
                .remove(&self.config.scratch_root, &name);
            return Err(rollback_failure(
                format!("cannot create the exclusive browser directory {name}: {error}"),
                &name,
                rollback,
            ));
        }
        let temp = match open_runtime_root(&self.config.runtime_root) {
            Ok(directory) => directory,
            Err(failure) => {
                let rollback = self
                    .support
                    .directories
                    .remove(&self.config.scratch_root, &name);
                return Err(rollback_failure(failure.to_string(), &name, rollback));
            }
        };
        if let Err(error) = temp.create_dir(&runtime_name) {
            let rollback = self
                .support
                .directories
                .remove(&self.config.scratch_root, &name);
            return Err(rollback_failure(
                format!("cannot create the exclusive socket directory {runtime_name}: {error}"),
                &name,
                rollback,
            ));
        }
        Ok(Lease {
            session,
            namespace,
            name,
            base,
            home,
            browser,
            runtime,
            runtime_name,
            generation,
        })
    }
}

impl AgentBrowserAdapter {
    pub(super) fn arguments(&self, lease: &Lease) -> Vec<OsString> {
        let mut arguments = vec![
            OsString::from("--session"),
            OsString::from(&lease.session),
            OsString::from("--namespace"),
            OsString::from(&lease.namespace),
            OsString::from("--no-auto-connect"),
        ];
        if let Some(chrome) = &self.config.chrome {
            arguments.push(OsString::from("--executable-path"));
            arguments.push(chrome.as_os_str().to_os_string());
        }
        arguments.extend([
            OsString::from("batch"),
            OsString::from("--json"),
            OsString::from("--bail"),
        ]);
        arguments
    }
}

pub(super) fn environment(lease: &Lease) -> Vec<(OsString, OsString)> {
    let runtime = lease.runtime.as_os_str().to_os_string();
    vec![
        (
            OsString::from("HOME"),
            lease.home.as_os_str().to_os_string(),
        ),
        (OsString::from("TMPDIR"), runtime.clone()),
        (OsString::from("XDG_RUNTIME_DIR"), runtime.clone()),
        (OsString::from("AGENT_BROWSER_SOCKET_DIR"), runtime),
        (OsString::from("PATH"), OsString::from("/usr/bin:/bin")),
        (
            OsString::from("PLAYWRIGHT_BROWSERS_PATH"),
            lease.browser.as_os_str().to_os_string(),
        ),
    ]
}

fn create_exclusive_dir(root: &std::path::Path, name: &str) -> Result<(), String> {
    Dir::create_ambient_dir_all(root, ambient_authority())
        .map_err(|error| format!("cannot create {}: {error}", root.display()))?;
    let directory = Dir::open_ambient_dir(root, ambient_authority())
        .map_err(|error| format!("cannot open {}: {error}", root.display()))?;
    directory
        .create_dir(name)
        .map_err(|error| format!("cannot create {name}: {error}"))
}

fn rollback_failure(
    primary: String,
    name: &str,
    rollback: Result<(), String>,
) -> MeasurementFailure {
    match rollback {
        Ok(()) => MeasurementFailure::Unavailable(primary),
        Err(error) => MeasurementFailure::Unavailable(format!(
            "{primary}; rollback of {name} failed: {error}"
        )),
    }
}

fn open_runtime_root(path: &std::path::Path) -> Result<Dir, MeasurementFailure> {
    Dir::open_ambient_dir(path, ambient_authority()).map_err(|error| {
        MeasurementFailure::Unavailable(format!("cannot open {}: {error}", path.display()))
    })
}

pub(super) fn open_shared_root(path: &std::path::Path) -> Result<Dir, MeasurementFailure> {
    Dir::create_ambient_dir_all(path, ambient_authority()).map_err(|error| {
        MeasurementFailure::Unavailable(format!("cannot create {}: {error}", path.display()))
    })?;
    Dir::open_ambient_dir(path, ambient_authority()).map_err(|error| {
        MeasurementFailure::Unavailable(format!("cannot open {}: {error}", path.display()))
    })
}
