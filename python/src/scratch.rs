//! Scratch-root ownership for the Python pool.
//!
//! The pool creates, claims and removes its per-pool scratch directory while
//! leaving callers free to supply a root the pool must not remove. The
//! `ScratchEnvironment` seam isolates ambient filesystem and process
//! operations so ownership policy can be unit-tested without touching the
//! filesystem.

use std::{
    io::ErrorKind,
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
};

use cap_std::{ambient_authority, fs::Dir};

/// Pools can be constructed concurrently, so a process-wide counter keeps
/// their temporary scratch names distinct. It carries no domain state.
static NEXT_POOL: AtomicU64 = AtomicU64::new(0);

/// Ambient filesystem and process operations used by the scratch owner.
pub(crate) trait ScratchEnvironment: Send + Sync {
    /// Returns the process working directory.
    fn current_dir(&self) -> Result<PathBuf, String>;
    /// Returns the temporary directory used for generated root names.
    fn temp_dir(&self) -> PathBuf;
    /// Returns the process identifier used in generated root names.
    fn process_id(&self) -> u32;
    /// Claims a generated root exclusively, refusing a pre-existing path.
    fn claim_root(&self, root: &Path) -> Result<(), String>;
    /// Creates a caller-supplied root, accepting an existing directory.
    fn create_root(&self, root: &Path) -> Result<(), String>;
    /// Removes an owned root, treating an already-missing root as success.
    fn remove_root(&self, root: &Path) -> Result<(), String>;
}

/// The production environment backed by ambient filesystem access.
pub(crate) struct SystemEnvironment;

impl ScratchEnvironment for SystemEnvironment {
    fn current_dir(&self) -> Result<PathBuf, String> {
        std::env::current_dir().map_err(|error| error.to_string())
    }

    fn temp_dir(&self) -> PathBuf { std::env::temp_dir() }

    fn process_id(&self) -> u32 { std::process::id() }

    fn claim_root(&self, root: &Path) -> Result<(), String> {
        let (parent, name) = parent_and_name(root)?;
        Dir::create_ambient_dir_all(parent, ambient_authority())
            .map_err(|error| format!("cannot create {}: {error}", parent.display()))?;
        let directory = Dir::open_ambient_dir(parent, ambient_authority())
            .map_err(|error| format!("cannot open {}: {error}", parent.display()))?;
        directory.create_dir(name).map_err(|error| {
            format!(
                "cannot claim the exclusive scratch root {}: {error}",
                root.display()
            )
        })
    }

    fn create_root(&self, root: &Path) -> Result<(), String> {
        Dir::create_ambient_dir_all(root, ambient_authority())
            .map_err(|error| format!("cannot create {}: {error}", root.display()))
    }

    fn remove_root(&self, root: &Path) -> Result<(), String> {
        let (parent, name) = parent_and_name(root)?;
        let directory = match Dir::open_ambient_dir(parent, ambient_authority()) {
            Ok(directory) => directory,
            // If the parent vanished, the owned root inside it is gone too; any
            // other open failure (permission, I/O) must still be reported.
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(()),
            Err(error) => return Err(format!("cannot open {}: {error}", parent.display())),
        };
        match directory.remove_dir_all(name) {
            Ok(()) => Ok(()),
            Err(error) if error.kind() == ErrorKind::NotFound => Ok(()),
            Err(error) => Err(format!("cannot remove {}: {error}", root.display())),
        }
    }
}

fn parent_and_name(path: &Path) -> Result<(&Path, &str), String> {
    let Some(parent) = path.parent() else {
        return Err("the scratch root has no parent".to_owned());
    };
    let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
        return Err("the scratch root name is not UTF-8".to_owned());
    };
    Ok((parent, name))
}

/// One pool's scratch root and ownership state.
#[derive(Debug)]
pub(crate) struct ScratchRoot {
    path: PathBuf,
    owns_scratch: bool,
}

impl ScratchRoot {
    /// Creates a generated owned root or a caller-supplied unowned root.
    pub(crate) fn create(
        given: Option<PathBuf>,
        environment: &dyn ScratchEnvironment,
    ) -> Result<Self, String> {
        if let Some(path) = given {
            environment.create_root(&path)?;
            return Ok(Self {
                path,
                owns_scratch: false,
            });
        }
        let serial = NEXT_POOL.fetch_add(1, Ordering::Relaxed);
        let path = environment.temp_dir().join(format!(
            "gallus-python-{}-{serial}",
            environment.process_id()
        ));
        environment.claim_root(&path)?;
        Ok(Self {
            path,
            owns_scratch: true,
        })
    }

    pub(crate) fn path(&self) -> &Path { &self.path }

    /// Removes an owned root and clears ownership only after removal succeeds.
    pub(crate) fn close(&mut self, environment: &dyn ScratchEnvironment) -> Result<(), String> {
        if !self.owns_scratch {
            return Ok(());
        }
        environment.remove_root(&self.path)?;
        self.owns_scratch = false;
        Ok(())
    }

    #[cfg(test)]
    fn is_owned(&self) -> bool { self.owns_scratch }
}

impl Drop for ScratchRoot {
    fn drop(&mut self) {
        if self.owns_scratch {
            tracing::warn!(
                category = "cleanup",
                "owned scratch root remains; leave the scope or call close explicitly"
            );
        }
    }
}

#[cfg(test)]
mod tests;
