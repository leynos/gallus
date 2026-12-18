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
        let directory = Dir::open_ambient_dir(parent, ambient_authority())
            .map_err(|error| format!("cannot open {}: {error}", parent.display()))?;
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
mod tests {
    //! Tests for scratch-root ownership and the environment seam.

    use std::{
        collections::HashSet,
        path::{Path, PathBuf},
        sync::Mutex,
    };

    use super::{ScratchEnvironment, ScratchRoot, SystemEnvironment};

    struct FakeEnvironment {
        existing: Mutex<HashSet<PathBuf>>,
        claims: Mutex<Vec<PathBuf>>,
        removes: Mutex<Vec<PathBuf>>,
        claim_error: Mutex<Option<String>>,
        remove_error: Mutex<Option<String>>,
    }

    impl FakeEnvironment {
        fn new() -> Self {
            Self {
                existing: Mutex::new(HashSet::new()),
                claims: Mutex::new(Vec::new()),
                removes: Mutex::new(Vec::new()),
                claim_error: Mutex::new(None),
                remove_error: Mutex::new(None),
            }
        }

        fn fail_claim(&self, message: &str) {
            *self.claim_error.lock().expect("claim error lock") = Some(message.to_owned());
        }

        fn fail_removal(&self, message: &str) {
            *self.remove_error.lock().expect("remove error lock") = Some(message.to_owned());
        }

        fn allow_removal(&self) { *self.remove_error.lock().expect("remove error lock") = None; }

        fn delete_externally(&self, root: &Path) {
            let was_present = self
                .existing
                .lock()
                .expect("existing roots lock")
                .remove(root);
            assert!(was_present, "the generated root must exist before deletion");
        }

        fn contains(&self, root: &Path) -> bool {
            self.existing
                .lock()
                .expect("existing roots lock")
                .contains(root)
        }

        fn claims(&self) -> Vec<PathBuf> { self.claims.lock().expect("claims lock").clone() }

        fn removes(&self) -> Vec<PathBuf> { self.removes.lock().expect("removes lock").clone() }
    }

    impl ScratchEnvironment for FakeEnvironment {
        fn current_dir(&self) -> Result<PathBuf, String> { Ok(PathBuf::from("/work")) }

        fn temp_dir(&self) -> PathBuf { PathBuf::from("/tmp") }

        fn process_id(&self) -> u32 { 4242 }

        fn claim_root(&self, root: &Path) -> Result<(), String> {
            self.claims
                .lock()
                .expect("claims lock")
                .push(root.to_path_buf());
            if let Some(message) = self.claim_error.lock().expect("claim error lock").clone() {
                return Err(message);
            }
            if !self
                .existing
                .lock()
                .expect("existing roots lock")
                .insert(root.to_path_buf())
            {
                return Err(format!("already exists: {}", root.display()));
            }
            Ok(())
        }

        fn create_root(&self, root: &Path) -> Result<(), String> {
            self.existing
                .lock()
                .expect("existing roots lock")
                .insert(root.to_path_buf());
            Ok(())
        }

        fn remove_root(&self, root: &Path) -> Result<(), String> {
            self.removes
                .lock()
                .expect("removes lock")
                .push(root.to_path_buf());
            if let Some(message) = self.remove_error.lock().expect("remove error lock").clone() {
                return Err(message);
            }
            self.existing
                .lock()
                .expect("existing roots lock")
                .remove(root);
            Ok(())
        }
    }

    #[test]
    fn a_generated_root_is_claimed_exclusively_and_removed_on_close() {
        let environment = FakeEnvironment::new();
        let mut root =
            ScratchRoot::create(None, &environment).expect("the generated root should exist");
        let path = root.path().to_path_buf();
        let prefix = "gallus-python-4242-";
        let name = path
            .file_name()
            .and_then(|name| name.to_str())
            .expect("the generated root should have a UTF-8 name");
        assert_eq!(
            path.parent(),
            Some(Path::new("/tmp")),
            "the root belongs under temp"
        );
        assert!(
            name.starts_with(prefix),
            "the root name should carry the pid prefix: {name}"
        );
        assert!(root.is_owned(), "a generated root is owned by its pool");
        assert_eq!(
            environment.claims(),
            vec![path.clone()],
            "the root must be claimed exclusively"
        );
        assert!(environment.contains(&path), "the claimed root must exist");
        root.close(&environment)
            .expect("the owned root should be removed");
        assert!(!root.is_owned(), "closing clears ownership");
        assert!(
            !environment.contains(&path),
            "closing removes the owned root"
        );
        root.close(&environment).expect("a second close is a no-op");
        assert_eq!(
            environment.removes(),
            vec![path],
            "closing removes exactly once"
        );
    }

    #[test]
    fn a_caller_supplied_root_is_created_without_ownership() {
        let environment = FakeEnvironment::new();
        let path = PathBuf::from("/caller/scratch");
        let mut root = ScratchRoot::create(Some(path.clone()), &environment)
            .expect("the caller root should be created");
        assert_eq!(root.path(), path.as_path(), "the caller path is retained");
        assert!(!root.is_owned(), "a caller-supplied root is not owned");
        assert!(
            environment.contains(&path),
            "the caller root must be created"
        );
        assert!(
            environment.claims().is_empty(),
            "the caller root is not claimed exclusively"
        );
        root.close(&environment)
            .expect("closing an unowned root is a no-op");
        assert!(
            environment.contains(&path),
            "a caller root must not be removed"
        );
        assert!(
            environment.removes().is_empty(),
            "no removal should be requested"
        );
    }

    #[test]
    fn a_claim_failure_is_reported() {
        let environment = FakeEnvironment::new();
        environment.fail_claim("the scratch root exists");
        let error = ScratchRoot::create(None, &environment)
            .expect_err("a failed claim must surface an error");
        assert!(
            error.contains("the scratch root exists"),
            "the claim error must be preserved: {error}"
        );
    }

    #[test]
    fn a_removal_failure_keeps_ownership_for_a_retry() {
        let environment = FakeEnvironment::new();
        environment.fail_removal("the root is busy");
        let mut root =
            ScratchRoot::create(None, &environment).expect("the generated root should exist");
        let error = root
            .close(&environment)
            .expect_err("a failed removal must surface an error");
        assert!(
            error.contains("the root is busy"),
            "the removal error must be preserved: {error}"
        );
        assert!(
            root.is_owned(),
            "failed removal must keep ownership for a retry"
        );
        environment.allow_removal();
        root.close(&environment)
            .expect("a retry should remove the root");
        assert!(!root.is_owned(), "a successful retry clears ownership");
    }

    #[test]
    fn a_missing_owned_root_is_treated_as_removed() {
        let environment = FakeEnvironment::new();
        let mut root =
            ScratchRoot::create(None, &environment).expect("the generated root should exist");
        let path = root.path().to_path_buf();
        environment.delete_externally(&path);
        root.close(&environment)
            .expect("an already-missing root counts as removed");
        assert!(!root.is_owned(), "a missing root still clears ownership");
        assert_eq!(
            environment.removes(),
            vec![path],
            "the removal is attempted once"
        );
    }

    #[test]
    fn the_system_environment_rejects_a_root_without_a_parent() {
        let error = SystemEnvironment
            .claim_root(Path::new("/"))
            .expect_err("a root without a parent must be rejected");
        assert!(
            error.contains("has no parent"),
            "the missing-parent error must be named: {error}"
        );
    }
}
