//! Process-table injection and survivor tests.

use std::{
    path::PathBuf,
    process::{Command, Stdio},
    sync::{Arc, Mutex, atomic::Ordering},
    time::Duration,
};

use cap_std::{ambient_authority, fs::Dir};
use wait_timeout::ChildExt;

use super::{
    super::{
        cleanup::{ProcessTable, SystemProcessTable},
        fs::{DirectoryOps, SystemDirectoryOps},
    },
    *,
};

#[cfg(target_os = "linux")]
#[test]
fn a_known_survivor_is_found_and_terminated() {
    let namespace = format!("gallus-survivor-{}-{}", std::process::id(), line!());
    let mut child = Command::new("/bin/sh")
        .args([
            "-c",
            "trap '' TERM; while :; do sleep 1; done",
            namespace.as_str(),
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .expect("the survivor process should start");
    let table = SystemProcessTable;
    let found = table
        .survivors(&namespace)
        .expect("the process scan should succeed");
    assert!(
        found.contains(&child.id()),
        "the scan must find the process whose command line names the namespace: {found:?}"
    );
    table.terminate(&namespace, &found, Duration::from_millis(200));
    let status = child
        .wait_timeout(Duration::from_secs(5))
        .expect("the terminated survivor should be reapable");
    assert!(status.is_some(), "the owned process must be terminated");
    assert!(
        table
            .survivors(&namespace)
            .expect("the post-termination scan should succeed")
            .is_empty(),
        "no process naming the namespace may survive termination"
    );
}

struct FakeProcessTable {
    scans: Mutex<Vec<Result<Vec<u32>, String>>>,
    terminated: Mutex<Vec<(Vec<u32>, Duration)>>,
}

impl FakeProcessTable {
    fn new(scans: Vec<Result<Vec<u32>, String>>) -> Self {
        Self {
            scans: Mutex::new(scans),
            terminated: Mutex::new(Vec::new()),
        }
    }

    fn terminated(&self) -> Vec<(Vec<u32>, Duration)> {
        self.terminated
            .lock()
            .map_or_else(|_| Vec::new(), |terminated| terminated.clone())
    }
}

impl ProcessTable for FakeProcessTable {
    fn survivors(&self, _namespace: &str) -> Result<Vec<u32>, String> {
        self.scans.lock().map_or_else(
            |_| Err("the fake scan lock is poisoned".to_owned()),
            |mut scans| {
                if scans.is_empty() {
                    Ok(Vec::new())
                } else {
                    scans.remove(0)
                }
            },
        )
    }

    fn terminate(&self, _namespace: &str, processes: &[u32], grace: Duration) {
        if let Ok(mut terminated) = self.terminated.lock() {
            terminated.push((processes.to_vec(), grace));
        }
    }
}

fn adapter_with_table(
    root: &TempDir,
    runner: Arc<FakeRunner>,
    table: Arc<FakeProcessTable>,
) -> AgentBrowserAdapter {
    AgentBrowserAdapter::with_runner_and_processes(
        AgentBrowserConfig::new(
            PathBuf::from("/usr/bin/agent-browser"),
            root.path().to_path_buf(),
        ),
        runner,
        table,
        Arc::new(SystemDirectoryOps),
    )
}

#[rstest]
#[case(
    vec![Ok(vec![42]), Ok(Vec::new())],
    CaseStatus::Passed,
    "passed",
    vec![(vec![42], Duration::from_millis(200))]
)]
#[case(
    vec![Ok(vec![42]), Ok(vec![42])],
    CaseStatus::Error,
    "cleanup",
    vec![(vec![42], Duration::from_millis(200))]
)]
fn survivor_scans_drive_cleanup(
    #[case] scans: Vec<Result<Vec<u32>, String>>,
    #[case] status: CaseStatus,
    #[case] reason: &str,
    #[case] terminated: Vec<(Vec<u32>, Duration)>,
) {
    let root = TempDir::new().expect("the scratch root should exist");
    let table = Arc::new(FakeProcessTable::new(scans));
    let runner = FakeRunner::new(Mode::WellFormed(well_formed()));
    let adapter = adapter_with_table(&root, runner, Arc::clone(&table));
    let result = measure(&adapter);
    assert_eq!(
        result.status(),
        status,
        "the measured status must reflect the survivor scan"
    );
    assert_eq!(
        result.reason().name(),
        reason,
        "the primary reason must reflect the survivor scan"
    );
    assert_eq!(
        table.terminated(),
        terminated,
        "the injected process table must receive every survivor set"
    );
}

#[test]
fn a_failed_survivor_scan_is_a_cleanup_failure_and_quarantines() {
    let root = TempDir::new().expect("the scratch root should exist");
    let table = Arc::new(FakeProcessTable::new(vec![
        Err("proc unavailable".to_owned()),
        Err("proc unavailable".to_owned()),
    ]));
    let runner = FakeRunner::new(Mode::WellFormed(well_formed()));
    let adapter = adapter_with_table(&root, runner, table);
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
    let adapter = AgentBrowserAdapter::with_runner_and_processes(
        config,
        runner,
        table,
        Arc::new(SystemDirectoryOps),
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

#[tracing_test::traced_test]
#[test]
fn a_cleanup_failure_emits_a_quarantine_event() {
    let root = TempDir::new().expect("the scratch root should exist");
    let runner = FakeRunner::with_close_failure(Mode::WellFormed(well_formed()));
    let table = Arc::new(FakeProcessTable::new(Vec::new()));
    let adapter = adapter_with_table(&root, runner, table);
    let result = measure(&adapter);
    assert_eq!(
        result.reason().name(),
        "cleanup",
        "the close failure must be a cleanup error"
    );
    assert!(
        logs_contain("browser adapter entered quarantine"),
        "a cleanup failure must emit a quarantine event"
    );
}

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
        table,
        directories,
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
        table,
        injected,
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
fn the_adapter_records_bounded_metrics() {
    let recorder = metrics_util::debugging::DebuggingRecorder::new();
    let snapshotter = recorder.snapshotter();
    metrics::with_local_recorder(&recorder, || {
        let root = TempDir::new().expect("the scratch root should exist");
        let runner = FakeRunner::new(Mode::WellFormed(well_formed()));
        let table = Arc::new(FakeProcessTable::new(Vec::new()));
        let adapter = adapter_with_table(&root, runner, table);
        let result = measure(&adapter);
        assert_eq!(
            result.status(),
            CaseStatus::Passed,
            "the metrics sample must complete a passing case"
        );
    });
    let names: Vec<String> = snapshotter
        .snapshot()
        .into_vec()
        .into_iter()
        .map(|(key, ..)| key.key().name().to_owned())
        .collect();
    for expected in [
        "gallus.browser.case.outcomes",
        "gallus.browser.case.duration_ms",
        "gallus.browser.batch.duration_ms",
        "gallus.browser.cleanup.duration_ms",
    ] {
        assert!(
            names.iter().any(|name| name == expected),
            "the adapter must record {expected}; saw {names:?}"
        );
    }
}
