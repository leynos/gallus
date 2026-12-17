//! Process-table injection and survivor tests.

use std::{
    path::PathBuf,
    sync::{Arc, Mutex},
    time::Duration,
};

use proptest::prelude::*;

use super::{
    super::{
        Support,
        admission::OpenAdmission,
        fs::SystemDirectoryOps,
        ownership::{CaseOwnership, OwnershipScan, ProcessTable},
        trace::SystemClock,
    },
    fake::adapter_with_config,
    *,
};

pub(super) struct FakeProcessTable {
    scans: Mutex<Vec<Result<OwnershipScan, String>>>,
    terminated: Mutex<Vec<(Vec<u32>, Duration)>>,
}

impl FakeProcessTable {
    pub(super) fn new(scans: Vec<Result<OwnershipScan, String>>) -> Self {
        Self {
            scans: Mutex::new(scans),
            terminated: Mutex::new(Vec::new()),
        }
    }

    pub(super) fn owned(pids: Vec<u32>) -> OwnershipScan {
        OwnershipScan {
            owned: pids,
            unverified: Vec::new(),
        }
    }

    fn terminated(&self) -> Vec<(Vec<u32>, Duration)> {
        self.terminated
            .lock()
            .map_or_else(|_| Vec::new(), |terminated| terminated.clone())
    }
}

impl ProcessTable for FakeProcessTable {
    fn scan(&self, _ownership: &CaseOwnership) -> Result<OwnershipScan, String> {
        self.scans.lock().map_or_else(
            |_| Err("the fake scan lock is poisoned".to_owned()),
            |mut scans| {
                if scans.is_empty() {
                    Ok(OwnershipScan::default())
                } else {
                    scans.remove(0)
                }
            },
        )
    }

    fn terminate(&self, processes: &[u32], grace: Duration) {
        if let Ok(mut terminated) = self.terminated.lock() {
            terminated.push((processes.to_vec(), grace));
        }
    }
}

fn adapter_with_table(
    root: &TempDir,
    runner: Arc<FakeRunner>,
    table: Arc<FakeProcessTable>,
) -> (AgentBrowserAdapter, AgentBrowserConfig) {
    let config = AgentBrowserConfig::new(
        PathBuf::from("/usr/bin/agent-browser"),
        root.path().to_path_buf(),
    );
    let adapter = AgentBrowserAdapter::with_runner_and_processes(
        config.clone(),
        runner,
        Support {
            processes: table,
            directories: Arc::new(SystemDirectoryOps),
            clock: Arc::new(SystemClock),
            admission: Arc::new(OpenAdmission),
        },
    );
    (adapter, config)
}

#[rstest]
#[case(
    vec![Ok(FakeProcessTable::owned(vec![42])), Ok(FakeProcessTable::owned(Vec::new()))],
    CaseStatus::Passed,
    "passed"
)]
#[case(
    vec![Ok(FakeProcessTable::owned(vec![42])), Ok(FakeProcessTable::owned(vec![42]))],
    CaseStatus::Error,
    "cleanup"
)]
fn survivor_scans_drive_cleanup(
    #[case] scans: Vec<Result<OwnershipScan, String>>,
    #[case] status: CaseStatus,
    #[case] reason: &str,
) {
    let root = TempDir::new().expect("the scratch root should exist");
    let table = Arc::new(FakeProcessTable::new(scans));
    let runner = FakeRunner::new(Mode::WellFormed(well_formed()));
    let (adapter, config) = adapter_with_table(&root, runner, Arc::clone(&table));
    let survivor_grace = config.survivor_grace;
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
    // The grace is the configured survivor grace capped by the remaining case
    // budget, so it must be positive yet never exceed the configured grace.
    assert!(
        terminated
            .iter()
            .all(|(_, grace)| *grace > Duration::ZERO && *grace <= survivor_grace),
        "the survivor grace must stay inside the configured grace: {terminated:?}"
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
    let (adapter, _config) = adapter_with_table(&root, runner, table);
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
        let (adapter, _config) = adapter_with_table(&root, runner, table);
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
        let (adapter, _config) = adapter_with_table(&root, runner, table);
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

/// A labelled process with no lease scope must quarantine the slot instead of
/// being reused as if cleanup had been verified.
#[test]
fn an_unverified_process_blocks_reuse_without_being_killed() {
    let root = TempDir::new().expect("the scratch root should exist");
    let table = Arc::new(FakeProcessTable::new(vec![Ok(OwnershipScan {
        owned: Vec::new(),
        unverified: vec![99],
    })]));
    let runner = FakeRunner::new(Mode::WellFormed(well_formed()));
    let (adapter, _config) = adapter_with_table(&root, runner, table);
    let result = measure(&adapter);
    assert_eq!(
        result.reason().name(),
        "cleanup",
        "an unverified process must block reuse as a cleanup failure"
    );
    let second = measure(&adapter);
    assert_eq!(
        second.reason().name(),
        "quarantined",
        "an unverified process must quarantine the slot"
    );
}

#[test]
fn the_whole_case_is_bounded_when_close_times_out() {
    // A close that blocks for longer than the cleanup reserve must not push the
    // case past its whole-case budget: the adapter passes the remaining budget
    // as the close deadline, so the close is cut short there.
    let root = TempDir::new().expect("the scratch root should exist");
    let mut config = AgentBrowserConfig::new(
        PathBuf::from("/usr/bin/agent-browser"),
        root.path().to_path_buf(),
    );
    config.case_budget = Duration::from_secs(3);
    config.cleanup_budget = Duration::from_secs(1);
    let runner =
        FakeRunner::with_close_delay(Mode::WellFormed(well_formed()), Duration::from_secs(30));
    let adapter = adapter_with_config(runner, config);
    let started = std::time::Instant::now();
    let result = measure(&adapter);
    let elapsed = started.elapsed();
    // A close that runs past the budget leaves the survivor scan unbounded, so
    // it is skipped and the case reports a bounded cleanup failure rather than a
    // pass: cleanup could not verify the slot. The whole case still returns near
    // its budget.
    assert_eq!(
        result.status(),
        CaseStatus::Error,
        "a close that overruns the budget must not yield a passing case: {result:?}"
    );
    assert_eq!(
        result.reason().name(),
        "cleanup",
        "the overrun must be reported as a cleanup failure: {result:?}"
    );
    assert!(
        elapsed < Duration::from_secs(6),
        "the whole case, including a timed-out close, must stay near its budget, took {elapsed:?}"
    );
}
