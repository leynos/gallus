//! Process-table injection and survivor tests.

use std::{
    path::PathBuf,
    process::{Command, Stdio},
    sync::{Arc, Mutex},
    time::Duration,
};

use proptest::prelude::*;
use wait_timeout::ChildExt;

use super::{
    super::{
        Support,
        admission::OpenAdmission,
        cleanup::{ProcessTable, SystemProcessTable},
        fs::SystemDirectoryOps,
        trace::SystemClock,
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

pub(super) struct FakeProcessTable {
    scans: Mutex<Vec<Result<Vec<u32>, String>>>,
    terminated: Mutex<Vec<(Vec<u32>, Duration)>>,
}

impl FakeProcessTable {
    pub(super) fn new(scans: Vec<Result<Vec<u32>, String>>) -> Self {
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
        Support {
            processes: table,
            directories: Arc::new(SystemDirectoryOps),
            clock: Arc::new(SystemClock),
            admission: Arc::new(OpenAdmission),
        },
    )
}

#[rstest]
#[case(
    vec![Ok(vec![42]), Ok(Vec::new())],
    CaseStatus::Passed,
    "passed"
)]
#[case(
    vec![Ok(vec![42]), Ok(vec![42])],
    CaseStatus::Error,
    "cleanup"
)]
fn survivor_scans_drive_cleanup(
    #[case] scans: Vec<Result<Vec<u32>, String>>,
    #[case] status: CaseStatus,
    #[case] reason: &str,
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
    let terminated = table.terminated();
    assert_eq!(
        terminated
            .iter()
            .map(|(pids, _)| pids.clone())
            .collect::<Vec<_>>(),
        vec![vec![42]],
        "the injected process table must receive the survivor set"
    );
    // The grace is drawn from the remaining case budget, so it must be
    // positive yet never exceed the whole-case budget.
    assert!(
        terminated
            .iter()
            .all(|(_, grace)| *grace > Duration::ZERO && *grace <= Duration::from_secs(30)),
        "the survivor grace must stay inside the case budget: {terminated:?}"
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
        Support {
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

proptest! {
    #[test]
    fn adapter_generations_and_sessions_are_unique(count in 1usize..8) {
        let root = TempDir::new().expect("the scratch root should exist");
        let runner = FakeRunner::new(Mode::WellFormed(well_formed()));
        let table = Arc::new(FakeProcessTable::new(Vec::new()));
        let adapter = adapter_with_table(&root, runner, table);
        let mut generations = Vec::new();
        let mut sessions = std::collections::HashSet::new();
        for _ in 0..count {
            let result = measure(&adapter);
            let evidence = result.evidence().expect("a measured case must carry evidence");
            generations.push(evidence.generation);
            sessions.insert(evidence.session.clone());
        }
        prop_assert_eq!(sessions.len(), count, "every lease must own a distinct session");
        prop_assert!(
            generations.windows(2).all(|window| {
                window.first().zip(window.get(1)).is_some_and(|(left, right)| right > left)
            }),
            "generations must increase strictly: {generations:?}"
        );
    }
}

#[test]
fn ownership_requires_a_whole_argument() {
    let namespace = format!("gallus-own-{}-{}", std::process::id(), line!());
    let lookalike = format!("http://example.test/{namespace}.html");
    let mut decoy = Command::new("/bin/sh")
        .args(["-c", "sleep 30", lookalike.as_str()])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .expect("the decoy process should start");
    let table = SystemProcessTable;
    let found = table
        .survivors(&namespace)
        .expect("the process scan should succeed");
    assert!(
        !found.contains(&decoy.id()),
        "a command line that merely contains the namespace is not owned: {found:?}"
    );
    drop(decoy.kill());
    drop(decoy.wait());
}
