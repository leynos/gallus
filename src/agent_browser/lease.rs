//! Owned lease identities for one browser case.
//!
//! A lease owns the case's scratch directory, private home, short socket
//! directory, session name, and namespace. Creation is exclusive: each
//! directory is created rather than reused, and a later acquisition failure
//! releases the directories the current lease already acquired.

use std::{ffi::OsString, path::PathBuf, sync::atomic::Ordering};

use cap_std::{ambient_authority, fs::Dir};

use super::{AgentBrowserAdapter, ownership::CaseOwnership};
use crate::case::{BatchOutcome, MeasurementFailure, SessionEvidence};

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
    pub(super) fn evidence(&self, batch: BatchOutcome) -> SessionEvidence {
        SessionEvidence {
            session: self.session.clone(),
            namespace: self.namespace.clone(),
            generation: self.generation,
            batch,
        }
    }

    /// The launch-time identities that establish ownership of the case's tree.
    ///
    /// The home and runtime directories are written into the child's
    /// environment, so a process that inherited them can be proven to belong
    /// to this case even after the daemon detaches into its own session.
    pub(super) fn ownership(&self) -> CaseOwnership {
        CaseOwnership::new(
            self.session.clone(),
            self.namespace.clone(),
            vec![self.home.clone(), self.runtime.clone()],
        )
    }
}

impl AgentBrowserAdapter {
    pub(super) fn lease(&self, generation: u64) -> Result<Lease, MeasurementFailure> {
        let identities = LeaseIdentities::new(self, generation)?;
        self.create_lease_directories(&identities)?;
        Ok(identities.into_lease())
    }

    fn create_lease_directories(
        &self,
        identities: &LeaseIdentities,
    ) -> Result<(), MeasurementFailure> {
        let name = &identities.name;
        let scratch = open_shared_root(&self.config.scratch_root)?;
        scratch.create_dir(name).map_err(|error| {
            MeasurementFailure::Unavailable(format!(
                "cannot create the exclusive case directory {name}: {error}"
            ))
        })?;
        let base_dir = self.open_case_dir(&identities.name)?;
        self.create_home(&base_dir, &identities.name)?;
        if let Err(error) = create_exclusive_dir(&self.config.browser_root, name) {
            return Err(self.rollback_scratch(&identities.name, error));
        }
        let temp = match open_runtime_root(&self.config.runtime_root) {
            Ok(directory) => directory,
            Err(failure) => {
                // The browser directory is already acquired, so it must be
                // released as well as the scratch tree.
                return Err(self.rollback_all(&identities.name, failure.to_string()));
            }
        };
        if let Err(error) = temp.create_dir(&identities.runtime_name) {
            return Err(self.rollback_all(
                &identities.name,
                format!(
                    "cannot create the exclusive socket directory {}: {error}",
                    identities.runtime_name
                ),
            ));
        }
        Ok(())
    }

    fn rollback_scratch(&self, name: &str, primary: String) -> MeasurementFailure {
        let rollback = self
            .support
            .directories
            .remove(&self.config.scratch_root, name);
        rollback_failure(primary, name, rollback)
    }

    /// Releases the scratch tree and the browser directory, reporting both
    /// failures alongside the primary error.
    fn rollback_all(&self, name: &str, primary: String) -> MeasurementFailure {
        let scratch = self
            .support
            .directories
            .remove(&self.config.scratch_root, name);
        let browser = self
            .support
            .directories
            .remove(&self.config.browser_root, name);
        let with_scratch = rollback_failure(primary, name, scratch);
        match browser {
            Ok(()) => with_scratch,
            Err(error) => MeasurementFailure::Unavailable(format!(
                "{with_scratch}; browser rollback failed: {error}"
            )),
        }
    }

    fn open_case_dir(&self, name: &str) -> Result<Dir, MeasurementFailure> {
        Dir::open_ambient_dir(&self.config.scratch_root, ambient_authority())
            .and_then(|root| root.open_dir(name))
            .map_err(|error| self.rollback_scratch(name, format!("cannot open {name}: {error}")))
    }

    fn create_home(&self, base: &Dir, name: &str) -> Result<(), MeasurementFailure> {
        base.create_dir("home").map_err(|error| {
            self.rollback_scratch(name, format!("cannot create the case home: {error}"))
        })
    }
}

/// The generated names and paths of one lease, fixed before any directory is
/// created so rollback can name every acquired resource.
struct LeaseIdentities {
    session: String,
    namespace: String,
    name: String,
    base: PathBuf,
    home: PathBuf,
    browser: PathBuf,
    runtime: PathBuf,
    runtime_name: String,
    generation: u64,
}

impl LeaseIdentities {
    fn new(adapter: &AgentBrowserAdapter, generation: u64) -> Result<Self, MeasurementFailure> {
        let serial = adapter.serial.fetch_add(1, Ordering::Relaxed);
        let unique = format!(
            "{}-{}-{generation}-{serial}",
            std::process::id(),
            adapter.id
        );
        let name = format!("case-{unique}");
        // The home directory is written into the child's HOME, and the child
        // runs with `current_dir` set to the case directory. A relative root
        // would therefore resolve the home beneath the case and be handed to
        // the child as a relative HOME, so every root is made absolute first.
        let scratch_root = absolute_root("scratch", &adapter.config.scratch_root)?;
        let browser_root = absolute_root("browser", &adapter.config.browser_root)?;
        let runtime_root = absolute_root("runtime", &adapter.config.runtime_root)?;
        let base = scratch_root.join(&name);
        // agent-browser limits a session socket path to 103 bytes. The case
        // scratch directory under the worktree is far too long, so the daemon
        // socket lives in a short, owned directory under the system temporary
        // directory.
        let runtime_name = format!("gallus-{unique}");
        Ok(Self {
            session: format!("gallus-{unique}"),
            namespace: format!("gallus-{unique}"),
            home: base.join("home"),
            browser: browser_root.join(&name),
            runtime: runtime_root.join(&runtime_name),
            runtime_name,
            base,
            name,
            generation,
        })
    }

    fn into_lease(self) -> Lease {
        Lease {
            session: self.session,
            namespace: self.namespace,
            name: self.name,
            base: self.base,
            home: self.home,
            browser: self.browser,
            runtime: self.runtime,
            runtime_name: self.runtime_name,
            generation: self.generation,
        }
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

/// Returns `root` as an absolute path, resolved against the working directory.
///
/// The child inherits the case home as `HOME`, and the runner sets the case
/// directory as the child's working directory, so a relative root would be
/// ambiguous. An empty root is rejected rather than silently meaning the
/// working directory.
fn absolute_root(label: &str, root: &std::path::Path) -> Result<PathBuf, MeasurementFailure> {
    if root.as_os_str().is_empty() {
        return Err(MeasurementFailure::Unavailable(format!(
            "the {label} root is empty"
        )));
    }
    if root.is_absolute() {
        return Ok(root.to_path_buf());
    }
    std::env::current_dir()
        .map(|base| base.join(root))
        .map_err(|error| {
            MeasurementFailure::Unavailable(format!(
                "cannot resolve the {label} root {}: {error}",
                root.display()
            ))
        })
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

#[cfg(test)]
mod tests {
    //! Tests for lease evidence identity retention.

    use super::Lease;
    use crate::case::BatchOutcome;

    fn lease() -> Lease {
        Lease {
            session: "gallus-test".to_owned(),
            namespace: "gallus-test".to_owned(),
            name: "case-test".to_owned(),
            base: std::path::PathBuf::from("/scratch/case-test"),
            home: std::path::PathBuf::from("/scratch/case-test/home"),
            browser: std::path::PathBuf::from("/browsers/case-test"),
            runtime: std::path::PathBuf::from("/runtime/gallus-test"),
            runtime_name: "gallus-test".to_owned(),
            generation: 7,
        }
    }

    #[test]
    fn evidence_carries_the_lease_identity_and_batch_outcome() {
        let lease = lease();
        let evidence = lease.evidence(BatchOutcome::Failed);
        assert_eq!(
            evidence.session, "gallus-test",
            "the session identity must be retained"
        );
        assert_eq!(
            evidence.namespace, "gallus-test",
            "the namespace identity must be retained"
        );
        assert_eq!(
            evidence.generation, 7,
            "the lease generation must be retained"
        );
        assert_eq!(
            evidence.batch,
            BatchOutcome::Failed,
            "the aggregate batch outcome must be recorded"
        );
    }
}
