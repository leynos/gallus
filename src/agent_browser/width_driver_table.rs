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
    directory_tests::FakeDirectoryOps,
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

    fn terminate(&self, processes: &[u32], grace: Duration) -> Result<(), String> {
        if let Ok(mut terminated) = self.terminated.lock() {
            terminated.push((processes.to_vec(), grace));
        }
        Ok(())
    }
}

pub(super) fn adapter_with_table(
    root: &TempDir,
    runner: Arc<FakeRunner>,
    table: Arc<FakeProcessTable>,
) -> (AgentBrowserAdapter, AgentBrowserConfig) {
    let config = AgentBrowserConfig::new(
        PathBuf::from("/usr/bin/agent-browser"),
        root.path().to_path_buf(),
    );
    let adapter = AgentBrowserAdapter::with_support(
        config.clone(),
        Support {
            runner,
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

struct SteppingClock {
    base: std::time::Instant,
    step: Duration,
    ticks: std::sync::atomic::AtomicU64,
}

impl SteppingClock {
    fn new(step: Duration) -> Self {
        Self {
            base: std::time::Instant::now(),
            step,
            ticks: std::sync::atomic::AtomicU64::new(0),
        }
    }
}

impl super::super::trace::Clock for SteppingClock {
    fn now(&self) -> std::time::Instant {
        let tick = self
            .ticks
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let saturated = u32::try_from(tick).unwrap_or(u32::MAX);
        self.base + self.step.saturating_mul(saturated)
    }
}

#[test]
fn the_survivor_scan_is_skipped_when_the_clock_passes_the_case_budget() {
    let root = TempDir::new().expect("the scratch root should exist");
    let runner = FakeRunner::new(Mode::WellFormed(well_formed()));
    let table = Arc::new(FakeProcessTable::new(vec![
        Ok(FakeProcessTable::owned(vec![42])),
        Ok(FakeProcessTable::owned(vec![42])),
    ]));
    let config = AgentBrowserConfig::new(
        PathBuf::from("/usr/bin/agent-browser"),
        root.path().to_path_buf(),
    );
    let processes: Arc<dyn ProcessTable> = table.clone();
    let adapter = AgentBrowserAdapter::with_support(
        config,
        Support {
            runner,
            processes,
            directories: Arc::new(SystemDirectoryOps),
            clock: Arc::new(SteppingClock::new(Duration::from_secs(10))),
            admission: Arc::new(OpenAdmission),
        },
    );
    let result = measure(&adapter);
    assert_eq!(
        result.status(),
        CaseStatus::Error,
        "a passed whole-case deadline must skip the survivor scan"
    );
    let detail = result.reason().detail().unwrap_or_default();
    assert!(
        detail.contains("skipped at the whole-case deadline"),
        "the skipped scan must be a bounded cleanup failure: {result:?}"
    );
    assert!(
        table.terminated().is_empty(),
        "no survivor may be terminated after the whole-case deadline"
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

#[rstest]
#[case(true, false, [true, true, true], "close")]
#[case(false, true, [true, true, true], "survivors")]
#[case(false, false, [true, true, true], "scratch")]
#[case(false, false, [false, true, true], "browser")]
#[case(false, false, [false, false, true], "runtime")]
fn cleanup_failures_report_the_first_step_in_order(
    #[case] close_fails: bool,
    #[case] scan_fails: bool,
    #[case] directory_failures: [bool; 3],
    #[case] expected: &str,
) {
    let scratch = TempDir::new().expect("the scratch root should exist");
    let browser = TempDir::new().expect("the browser root should exist");
    let runtime = TempDir::new().expect("the runtime root should exist");
    let mut config = AgentBrowserConfig::new(
        PathBuf::from("/usr/bin/agent-browser"),
        scratch.path().to_path_buf(),
    );
    config.browser_root = browser.path().to_path_buf();
    config.runtime_root = runtime.path().to_path_buf();
    let mode = Mode::WellFormed(well_formed());
    let runner = if close_fails {
        FakeRunner::with_close_failure(mode)
    } else {
        FakeRunner::new(mode)
    };
    let scans = if scan_fails {
        vec![Err("proc unavailable".to_owned())]
    } else {
        vec![Ok(FakeProcessTable::owned(Vec::new()))]
    };
    let failures = directory_failures
        .into_iter()
        .map(|fail| {
            if fail {
                Err("denied".to_owned())
            } else {
                Ok(())
            }
        })
        .collect();
    let adapter = AgentBrowserAdapter::with_support(
        config,
        Support {
            runner,
            processes: Arc::new(FakeProcessTable::new(scans)),
            directories: Arc::new(FakeDirectoryOps::new(failures)),
            clock: Arc::new(SystemClock),
            admission: Arc::new(OpenAdmission),
        },
    );
    let result = measure(&adapter);
    assert_eq!(
        result.reason().name(),
        "cleanup",
        "the first cleanup failure must remain primary"
    );
    let detail = result.reason().detail().unwrap_or_default();
    let fragment = match expected {
        "close" => "close exited".to_owned(),
        "survivors" => "cannot inspect owned processes".to_owned(),
        "scratch" => scratch.path().display().to_string(),
        "browser" => browser.path().display().to_string(),
        "runtime" => runtime.path().display().to_string(),
        other => other.to_owned(),
    };
    assert!(
        detail.contains(&fragment),
        "cleanup detail {detail:?} must identify {expected:?}"
    );
}
