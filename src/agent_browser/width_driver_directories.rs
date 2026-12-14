//! Directory-removal seam tests for lease rollback and cleanup.

use std::{
    path::PathBuf,
    sync::{Arc, Mutex, atomic::Ordering},
};

use cap_std::{ambient_authority, fs::Dir};

use super::{
    super::{Support, admission::OpenAdmission, fs::DirectoryOps, trace::SystemClock},
    table_tests::FakeProcessTable,
    *,
};

struct FakeDirectoryOps {
    failures: Mutex<Vec<Result<(), String>>>,
    removals: Mutex<Vec<(PathBuf, String)>>,
}

impl FakeDirectoryOps {
    fn new(failures: Vec<Result<(), String>>) -> Self {
        Self {
            failures: Mutex::new(failures),
            removals: Mutex::new(Vec::new()),
        }
    }

    fn removals(&self) -> Vec<(PathBuf, String)> {
        self.removals
            .lock()
            .map_or_else(|_| Vec::new(), |removals| removals.clone())
    }
}

impl DirectoryOps for FakeDirectoryOps {
    fn remove(&self, root: &std::path::Path, name: &str) -> Result<(), String> {
        if let Ok(mut removals) = self.removals.lock() {
            removals.push((root.to_path_buf(), name.to_owned()));
        }
        self.failures.lock().map_or_else(
            |_| Err("the fake removal lock is poisoned".to_owned()),
            |mut failures| {
                if failures.is_empty() {
                    Ok(())
                } else {
                    failures.remove(0)
                }
            },
        )
    }
}

#[test]
fn a_failed_lease_rollback_is_reported() {
    let root = TempDir::new().expect("the scratch root should exist");
    let runner = FakeRunner::new(Mode::WellFormed(well_formed()));
    let table = Arc::new(FakeProcessTable::new(Vec::new()));
    let directories = Arc::new(FakeDirectoryOps::new(vec![Err("denied".to_owned())]));
    let adapter = AgentBrowserAdapter::with_runner_and_processes(
        AgentBrowserConfig::new(
            PathBuf::from("/usr/bin/agent-browser"),
            root.path().to_path_buf(),
        ),
        runner,
        Support {
            processes: table,
            directories,
            clock: Arc::new(SystemClock),
            admission: Arc::new(OpenAdmission),
        },
    );
    let generation = 1;
    let serial = adapter.serial.load(Ordering::Relaxed);
    let unique = format!(
        "{}-{}-{generation}-{serial}",
        std::process::id(),
        adapter.id
    );
    let runtime_name = format!("gallus-{unique}");
    let temp = Dir::open_ambient_dir(std::env::temp_dir(), ambient_authority())
        .expect("the temporary directory should open");
    temp.create_dir(&runtime_name)
        .expect("the test should create the colliding socket directory");
    let failure = adapter
        .lease(generation)
        .expect_err("the colliding socket directory must fail the lease");
    assert!(
        matches!(
            failure,
            MeasurementFailure::Unavailable(ref detail)
                if detail.contains("rollback of case-") && detail.contains("denied")
        ),
        "the rollback failure must be reported with the lease failure: {failure:?}"
    );
    temp.remove_dir_all(&runtime_name)
        .expect("the test socket directory should be removable");
}

#[test]
fn a_failed_case_removal_is_a_cleanup_failure() {
    let root = TempDir::new().expect("the scratch root should exist");
    let runner = FakeRunner::new(Mode::WellFormed(well_formed()));
    let table = Arc::new(FakeProcessTable::new(Vec::new()));
    let directories = Arc::new(FakeDirectoryOps::new(vec![Err("denied".to_owned())]));
    let injected: Arc<dyn DirectoryOps> = directories.clone();
    let adapter = AgentBrowserAdapter::with_runner_and_processes(
        AgentBrowserConfig::new(
            PathBuf::from("/usr/bin/agent-browser"),
            root.path().to_path_buf(),
        ),
        runner,
        Support {
            processes: table,
            directories: injected,
            clock: Arc::new(SystemClock),
            admission: Arc::new(OpenAdmission),
        },
    );
    let result = measure(&adapter);
    assert_eq!(
        result.status(),
        CaseStatus::Error,
        "a failed directory removal must be a cleanup error"
    );
    assert!(
        !directories.removals().is_empty(),
        "cleanup must attempt the injected directory removal"
    );
    assert_eq!(
        result.reason().name(),
        "cleanup",
        "the removal failure must be the primary cleanup reason"
    );
}
