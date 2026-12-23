//! Directory-removal seam tests for lease rollback and cleanup.

use std::{
    path::PathBuf,
    sync::{Arc, Mutex, atomic::Ordering},
    time::Duration,
};

use cap_std::{ambient_authority, fs::Dir};

use super::{
    super::{
        Support,
        admission::OpenAdmission,
        fs::{DirectoryOps, SystemDirectoryOps},
        trace::SystemClock,
    },
    table_tests::{FakeProcessTable, adapter_with_table},
    *,
};

pub(super) struct FakeDirectoryOps {
    failures: Mutex<Vec<Result<(), String>>>,
    removals: Mutex<Vec<(PathBuf, String)>>,
}

impl FakeDirectoryOps {
    pub(super) fn new(failures: Vec<Result<(), String>>) -> Self {
        Self {
            failures: Mutex::new(failures),
            removals: Mutex::new(Vec::new()),
        }
    }

    pub(super) fn removals(&self) -> Vec<(PathBuf, String)> {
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
    let adapter = AgentBrowserAdapter::with_support(
        AgentBrowserConfig::new(
            PathBuf::from("/usr/bin/agent-browser"),
            root.path().to_path_buf(),
        ),
        Support {
            runner,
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
    let adapter = AgentBrowserAdapter::with_support(
        AgentBrowserConfig::new(
            PathBuf::from("/usr/bin/agent-browser"),
            root.path().to_path_buf(),
        ),
        Support {
            runner,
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

#[test]
fn a_runtime_root_failure_rolls_back_the_browser_directory() {
    let root = TempDir::new().expect("the scratch root should exist");
    let runtime = TempDir::new().expect("the runtime root should exist");
    let browser = TempDir::new().expect("the browser root should exist");
    let runner = FakeRunner::new(Mode::WellFormed(well_formed()));
    let table = Arc::new(FakeProcessTable::new(Vec::new()));
    let directories = Arc::new(FakeDirectoryOps::new(Vec::new()));
    let injected: Arc<dyn DirectoryOps> = directories.clone();
    let mut config = AgentBrowserConfig::new(
        PathBuf::from("/usr/bin/agent-browser"),
        root.path().to_path_buf(),
    );
    config.runtime_root = runtime.path().join("missing");
    config.browser_root = browser.path().to_path_buf();
    let adapter = AgentBrowserAdapter::with_support(
        config,
        Support {
            runner,
            processes: table,
            directories: injected,
            clock: Arc::new(SystemClock),
            admission: Arc::new(OpenAdmission),
        },
    );
    let failure = adapter
        .lease(1)
        .expect_err("a missing runtime root must reject the lease");
    assert!(
        matches!(failure, MeasurementFailure::Unavailable(_)),
        "the runtime failure must be an unavailable runtime: {failure:?}"
    );
    let removals = directories.removals();
    let browser_root = browser.path().to_path_buf();
    assert!(
        removals
            .iter()
            .any(|(removed_from, _)| removed_from == &browser_root),
        "the browser directory must be rolled back: {removals:?}"
    );
}

#[test]
fn a_socket_creation_failure_rolls_back_browser_and_scratch() {
    let root = TempDir::new().expect("the scratch root should exist");
    let runtime = TempDir::new().expect("the runtime root should exist");
    let browser = TempDir::new().expect("the browser root should exist");
    let runner = FakeRunner::new(Mode::WellFormed(well_formed()));
    let table = Arc::new(FakeProcessTable::new(Vec::new()));
    let directories = Arc::new(FakeDirectoryOps::new(Vec::new()));
    let injected: Arc<dyn DirectoryOps> = directories.clone();
    let mut config = AgentBrowserConfig::new(
        PathBuf::from("/usr/bin/agent-browser"),
        root.path().to_path_buf(),
    );
    config.runtime_root = runtime.path().to_path_buf();
    config.browser_root = browser.path().to_path_buf();
    let adapter = AgentBrowserAdapter::with_support(
        config,
        Support {
            runner,
            processes: table,
            directories: injected,
            clock: Arc::new(SystemClock),
            admission: Arc::new(OpenAdmission),
        },
    );
    // Generate the identifiers the adapter will use, then occupy the socket name.
    let generation = 1;
    let serial = adapter.serial.load(Ordering::Relaxed);
    let unique = format!(
        "{}-{}-{generation}-{serial}",
        std::process::id(),
        adapter.id
    );
    let runtime_name = format!("gallus-{unique}");
    let temp = Dir::open_ambient_dir(runtime.path(), ambient_authority())
        .expect("the runtime root should open");
    temp.create_dir(&runtime_name)
        .expect("the test should occupy the socket name");
    let failure = adapter
        .lease(generation)
        .expect_err("an occupied socket directory must reject the lease");
    assert!(
        matches!(
            failure,
            MeasurementFailure::Unavailable(ref detail) if detail.contains("socket directory")
        ),
        "the socket collision must be an unavailable runtime: {failure:?}"
    );
    let removals = directories.removals();
    let scratch_root = root.path().to_path_buf();
    let browser_root = browser.path().to_path_buf();
    assert!(
        removals
            .iter()
            .any(|(removed_from, _)| removed_from == &scratch_root),
        "the scratch directory must be rolled back: {removals:?}"
    );
    assert!(
        removals
            .iter()
            .any(|(removed_from, _)| removed_from == &browser_root),
        "the browser directory must be rolled back: {removals:?}"
    );
    temp.remove_dir_all(&runtime_name)
        .expect("the test socket directory should be removable");
}

#[test]
fn a_custom_runtime_root_is_used_and_cleaned() {
    let root = TempDir::new().expect("the scratch root should exist");
    let runtime = TempDir::new().expect("the runtime root should exist");
    let mut config = AgentBrowserConfig::new(
        PathBuf::from("/usr/bin/agent-browser"),
        root.path().to_path_buf(),
    );
    config.runtime_root = runtime.path().to_path_buf();
    let runner = FakeRunner::new(Mode::WellFormed(well_formed()));
    let table = Arc::new(FakeProcessTable::new(Vec::new()));
    let adapter = AgentBrowserAdapter::with_support(
        config,
        Support {
            runner,
            processes: table,
            directories: Arc::new(SystemDirectoryOps),
            clock: Arc::new(SystemClock),
            admission: Arc::new(OpenAdmission),
        },
    );
    let result = measure(&adapter);
    assert_eq!(
        result.status(),
        CaseStatus::Passed,
        "a custom runtime root must not change the measurement"
    );
    assert!(
        is_empty(runtime.path()),
        "the runtime directory must be removed from the injected root"
    );
}

static METRICS: std::sync::OnceLock<metrics_util::debugging::Snapshotter> =
    std::sync::OnceLock::new();

fn global_metrics_snapshotter() -> &'static metrics_util::debugging::Snapshotter {
    METRICS.get_or_init(|| {
        let recorder = metrics_util::debugging::DebuggingRecorder::new();
        let snapshotter = recorder.snapshotter();
        recorder
            .install()
            .expect("no other test installs a global metrics recorder");
        snapshotter
    })
}

#[test]
fn the_adapter_records_bounded_metrics() {
    // `make test` uses nextest, which runs each test in its own process, so
    // this global recorder observes only this case's metrics. Compare deltas
    // rather than presence so a case that emits nothing cannot pass on another
    // case's samples.
    let snapshotter = global_metrics_snapshotter();
    let before = snapshot_names(snapshotter);
    let root = TempDir::new().expect("the scratch root should exist");
    let runner = FakeRunner::new(Mode::WellFormed(well_formed()));
    let table = Arc::new(FakeProcessTable::new(Vec::new()));
    let (adapter, _config) = adapter_with_table(&root, runner, table);
    let result = measure(&adapter);
    assert_eq!(
        result.status(),
        CaseStatus::Passed,
        "the metrics sample must complete a passing case"
    );
    let after = snapshot_names(snapshotter);
    for expected in [
        "gallus.browser.case.outcomes",
        "gallus.browser.case.duration_ms",
        "gallus.browser.batch.duration_ms",
        "gallus.browser.cleanup.duration_ms",
    ] {
        let delta = after
            .get(expected)
            .copied()
            .unwrap_or(0)
            .saturating_sub(before.get(expected).copied().unwrap_or(0));
        assert!(
            delta >= 1,
            "the adapter must record {expected} during this case; delta={delta}, \
             before={before:?}, after={after:?}"
        );
    }
}

fn snapshot_names(
    snapshotter: &metrics_util::debugging::Snapshotter,
) -> std::collections::BTreeMap<String, usize> {
    let mut names = std::collections::BTreeMap::new();
    for (key, ..) in snapshotter.snapshot().into_vec() {
        *names.entry(key.key().name().to_owned()).or_insert(0) += 1;
    }
    names
}

#[test]
fn a_failed_survivor_scan_is_a_cleanup_failure_and_quarantines() {
    let root = TempDir::new().expect("the scratch root should exist");
    let table = Arc::new(FakeProcessTable::new(vec![
        Err("proc unavailable".to_owned()),
        Err("proc unavailable".to_owned()),
    ]));
    let runner = FakeRunner::new(Mode::WellFormed(well_formed()));
    let (adapter, _config) = adapter_with_table(&root, runner, table);
    let first = measure(&adapter);
    assert_eq!(
        first.status(),
        CaseStatus::Error,
        "a failed survivor scan must be a cleanup error"
    );
    assert_eq!(
        first.reason().name(),
        "cleanup",
        "the cleanup failure must be primary"
    );
    let second = measure(&adapter);
    assert_eq!(
        second.reason().name(),
        "quarantined",
        "the cleanup failure must quarantine the adapter"
    );
}

#[test]
fn an_unrepresentable_case_budget_does_not_overflow_cleanup() {
    let root = TempDir::new().expect("the scratch root should exist");
    let mut config = AgentBrowserConfig::new(
        PathBuf::from("/usr/bin/agent-browser"),
        root.path().to_path_buf(),
    );
    config.case_budget = Duration::MAX;
    let runner = FakeRunner::new(Mode::WellFormed(well_formed()));
    let adapter = AgentBrowserAdapter::with_support(
        config,
        Support {
            runner,
            processes: Arc::new(FakeProcessTable::new(Vec::new())),
            directories: Arc::new(SystemDirectoryOps),
            clock: Arc::new(SystemClock),
            admission: Arc::new(OpenAdmission),
        },
    );
    let result = measure(&adapter);
    assert_eq!(
        result.status(),
        CaseStatus::Passed,
        "an unrepresentable deadline must not panic cleanup: {result:?}"
    );
}
