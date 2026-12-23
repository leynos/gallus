//! Caller-deadline ownership tests with gated directory removal and survivor
//! termination.
//!
//! Each test drives the public measurement path while cleanup is held past its
//! caller budget, proving the caller returns a pending result while the
//! supervisor retains admission and scratch ownership until the gate releases.

use std::{
    collections::VecDeque,
    sync::{Arc, Mutex, atomic::AtomicBool, mpsc},
    time::{Duration, Instant},
};

use tempfile::TempDir;

use super::{
    cancel_support::{GatedDirectories, gated_adapter, measure_on, short_config},
    fake::{FakeRunner, Mode},
    support::FakeProcessTable,
};
use crate::{
    agent_browser::{
        AgentBrowserAdapter,
        AgentBrowserConfig,
        Support,
        admission::{Admission, SharedAdmission},
        fs::SystemDirectoryOps,
        ownership::{CaseOwnership, OwnershipScan, ProcessTable},
        trace::{Clock, SystemClock},
    },
    case::{BatchOutcome, CaseResult, CaseStatus},
};

/// Releases a gated cleanup seam when the test finishes, including unwinding.
struct ReleaseOnDrop(Option<mpsc::Sender<()>>);

impl ReleaseOnDrop {
    fn send(&mut self) {
        if let Some(sender) = self.0.take() {
            let _ = sender.send(()).ok();
        }
    }
}

impl Drop for ReleaseOnDrop {
    fn drop(&mut self) { self.send(); }
}

/// A process table whose survivor scan owns one process, records every scan
/// deadline, rejects expired deadlines, and blocks termination until released.
struct GatedTerminationTable {
    scans: Mutex<VecDeque<OwnershipScan>>,
    deadlines: Mutex<Vec<Option<Instant>>>,
    reached: mpsc::Sender<()>,
    release: Mutex<mpsc::Receiver<()>>,
}

impl GatedTerminationTable {
    fn deadlines(&self) -> Vec<Option<Instant>> {
        self.deadlines
            .lock()
            .map_or_else(|_| Vec::new(), |deadlines| deadlines.clone())
    }
}

impl ProcessTable for GatedTerminationTable {
    fn scan(&self, _ownership: &CaseOwnership) -> Result<OwnershipScan, String> {
        self.scans.lock().map_or_else(
            |_| Err("the termination scan lock is poisoned".to_owned()),
            |mut scans| Ok(scans.pop_front().unwrap_or_default()),
        )
    }

    fn scan_before(
        &self,
        ownership: &CaseOwnership,
        deadline: Option<Instant>,
        clock: &dyn Clock,
    ) -> Result<OwnershipScan, String> {
        if let Ok(mut deadlines) = self.deadlines.lock() {
            deadlines.push(deadline);
        }
        if deadline.is_some_and(|limit| clock.now() >= limit) {
            return Err("the process scan reached its deadline".to_owned());
        }
        self.scan(ownership)
    }

    fn terminate(&self, _processes: &[u32], _grace: Duration) -> Result<(), String> {
        let _ = self.reached.send(()).ok();
        let receiver = self
            .release
            .lock()
            .map_err(|_| "the termination gate lock is poisoned".to_owned())?;
        match receiver.recv_timeout(Duration::from_secs(30)) {
            Ok(()) | Err(mpsc::RecvTimeoutError::Disconnected) => Ok(()),
            Err(mpsc::RecvTimeoutError::Timeout) => {
                Err("the termination gate was not released".to_owned())
            }
        }
    }
}

/// Builds a one-second caller budget so a gated cleanup starts well before the
/// caller deadline while keeping the test short.
fn short_budget(root: &TempDir) -> crate::agent_browser::AgentBrowserConfig {
    let mut config = short_config(root);
    config.case_budget = Duration::from_secs(1);
    config.cleanup_budget = Duration::from_millis(300);
    config
}

/// Measures the adapter while its cleanup is gated, returning at the caller
/// budget. A receive failure releases the gate before propagating so the
/// scoped measurement thread can finish and be joined.
fn await_gated_result(
    adapter: &AgentBrowserAdapter,
    reached_rx: &mpsc::Receiver<()>,
    release: &mut ReleaseOnDrop,
) -> CaseResult {
    let (result_tx, result_rx) = mpsc::channel();
    std::thread::scope(|scope| {
        let handle = scope.spawn(|| {
            let result = measure_on(adapter);
            if result_tx.send(result).is_err() {
                // The test stopped listening; its assertions report the result.
            }
        });
        if let Err(error) = reached_rx.recv_timeout(Duration::from_secs(5)) {
            release.send();
            panic!("the gated cleanup must start before the caller deadline: {error}");
        }
        let pending = match result_rx.recv_timeout(Duration::from_secs(5)) {
            Ok(pending) => pending,
            Err(error) => {
                release.send();
                panic!("measure must return at its caller budget while cleanup is gated: {error}");
            }
        };
        handle.join().expect("the measure thread should finish");
        pending
    })
}

/// Asserts the pending result retains the completed measurement and batch.
fn assert_pending_cleanup(pending: &CaseResult, context: &str) {
    assert_eq!(
        pending.reason().name(),
        "cleanup",
        "{context} must return a pending cleanup result: {pending:?}"
    );
    assert!(
        pending
            .reason()
            .detail()
            .is_some_and(|detail| detail.contains("pending")),
        "{context} pending deadline detail must be explicit: {pending:?}"
    );
    assert_eq!(
        pending.measured(),
        Some(720),
        "{context} must retain its validated measurement: {pending:?}"
    );
    assert_eq!(
        pending.evidence().map(|evidence| evidence.batch),
        Some(BatchOutcome::Completed),
        "{context} must retain completed evidence: {pending:?}"
    );
}

/// Asserts a competing case is rejected while the cleanup gate holds ownership.
fn assert_busy_before_release(contender: &AgentBrowserAdapter) {
    let busy = measure_on(contender);
    assert_eq!(
        busy.reason().name(),
        "busy",
        "a competing case must be rejected before the cleanup gate releases: {busy:?}"
    );
}

/// Asserts the slot is reusable after the released cleanup verifies.
fn assert_follow_up_passes(adapter: &AgentBrowserAdapter) {
    let follow_up = measure_on(adapter);
    assert_eq!(
        follow_up.status(),
        CaseStatus::Passed,
        "the slot must be reusable after delayed cleanup verifies: {follow_up:?}"
    );
}

/// Builds a gated-termination adapter and a contender sharing its admission.
fn termination_fixture(
    root: &TempDir,
    config: AgentBrowserConfig,
    close_delay: Duration,
    scans: Vec<OwnershipScan>,
) -> (
    AgentBrowserAdapter,
    Arc<GatedTerminationTable>,
    AgentBrowserAdapter,
    mpsc::Receiver<()>,
    mpsc::Sender<()>,
) {
    let (reached_tx, reached_rx) = mpsc::channel();
    let (release_tx, release_rx) = mpsc::channel();
    let table = Arc::new(GatedTerminationTable {
        scans: Mutex::new(VecDeque::from(scans)),
        deadlines: Mutex::new(Vec::new()),
        reached: reached_tx,
        release: Mutex::new(release_rx),
    });
    let admission = Arc::new(SharedAdmission::default());
    let runner = FakeRunner::with_close_delay(Mode::WellFormed(super::well_formed()), close_delay);
    let adapter = AgentBrowserAdapter::with_support(
        config,
        Support {
            runner,
            processes: Arc::clone(&table) as Arc<dyn ProcessTable>,
            directories: Arc::new(SystemDirectoryOps),
            clock: Arc::new(SystemClock),
            admission: Arc::clone(&admission) as Arc<dyn Admission>,
        },
    );
    let contender = gated_adapter(
        FakeRunner::new(Mode::WellFormed(super::well_formed()))
            as Arc<dyn crate::agent_browser::process::ProcessRunner>,
        Arc::clone(&admission) as Arc<dyn Admission>,
        short_config(root),
    );
    (adapter, table, contender, reached_rx, release_tx)
}

/// Waits until `deadline` has elapsed, so a held gate crosses it.
fn wait_until(deadline: Instant) {
    let wait = deadline.saturating_duration_since(Instant::now());
    if !wait.is_zero() {
        std::thread::sleep(wait + Duration::from_millis(10));
    }
}

/// Returns the deadline recorded by one survivor scan.
fn recorded_deadline(table: &GatedTerminationTable, index: usize) -> Instant {
    table
        .deadlines()
        .get(index)
        .copied()
        .flatten()
        .expect("the survivor scan must record a bounded deadline")
}

#[test]
fn a_delayed_removal_past_the_caller_budget_keeps_ownership() {
    let root = TempDir::new().expect("the scratch root should exist");
    let (reached_tx, reached_rx) = mpsc::channel();
    let (release_tx, release_rx) = mpsc::channel();
    let directories = Arc::new(GatedDirectories {
        reached: reached_tx,
        release: Mutex::new(release_rx),
        released: AtomicBool::new(false),
    });
    let admission = Arc::new(SharedAdmission::default());
    let adapter = AgentBrowserAdapter::with_support(
        short_budget(&root),
        Support {
            runner: FakeRunner::new(Mode::WellFormed(super::well_formed())),
            processes: Arc::new(FakeProcessTable::new(Vec::new())),
            directories: directories as Arc<dyn super::super::fs::DirectoryOps>,
            clock: Arc::new(SystemClock),
            admission: Arc::clone(&admission) as Arc<dyn Admission>,
        },
    );
    let _drain = adapter.drain_guard();
    let contender = gated_adapter(
        FakeRunner::new(Mode::WellFormed(super::well_formed()))
            as Arc<dyn crate::agent_browser::process::ProcessRunner>,
        Arc::clone(&admission) as Arc<dyn Admission>,
        short_config(&root),
    );
    let mut release = ReleaseOnDrop(Some(release_tx));
    let pending = await_gated_result(&adapter, &reached_rx, &mut release);
    assert_pending_cleanup(&pending, "a gated removal");
    assert!(
        !super::fake::is_empty(root.path()),
        "the scratch directory must remain while removal is gated"
    );
    assert_busy_before_release(&contender);
    release.send();
    adapter.drain();
    assert!(
        super::fake::is_empty(root.path()),
        "the released removal must remove the scratch directory"
    );
    assert_follow_up_passes(&adapter);
}

#[test]
fn a_delayed_survivor_termination_grants_a_fresh_rescan_allowance() {
    let root = TempDir::new().expect("the scratch root should exist");
    let config = short_budget(&root);
    let (adapter, table, contender, reached_rx, release_tx) = termination_fixture(
        &root,
        config.clone(),
        Duration::ZERO,
        vec![
            FakeProcessTable::owned(vec![42]),
            FakeProcessTable::owned(Vec::new()),
        ],
    );
    let _drain = adapter.drain_guard();
    let mut release = ReleaseOnDrop(Some(release_tx));
    let pending = await_gated_result(&adapter, &reached_rx, &mut release);
    assert_pending_cleanup(&pending, "a gated termination");
    assert!(
        !super::fake::is_empty(root.path()),
        "the scratch directory must remain while termination is gated"
    );
    assert_busy_before_release(&contender);
    let first = recorded_deadline(&table, 0);
    assert!(
        Instant::now() >= first,
        "the case deadline must elapse before the termination gate releases"
    );
    let released_at = Instant::now();
    release.send();
    adapter.drain();
    let deadlines = table.deadlines();
    assert_eq!(
        deadlines.len(),
        2,
        "the initial scan and post-termination rescan must each record a deadline: {deadlines:?}"
    );
    let rescan = recorded_deadline(&table, 1);
    assert!(
        rescan > first && rescan >= released_at,
        "a termination crossing the original deadline must start one fresh rescan allowance: \
         first={first:?}, rescan={rescan:?}, released_at={released_at:?}"
    );
    assert!(
        super::fake::is_empty(root.path()),
        "the released termination must remove the scratch directory"
    );
    assert_follow_up_passes(&adapter);
}

#[test]
fn a_started_rescan_allowance_is_not_renewed_after_termination() {
    let root = TempDir::new().expect("the scratch root should exist");
    let mut config = short_config(&root);
    config.case_budget = Duration::from_millis(500);
    config.cleanup_budget = Duration::from_millis(200);
    let (adapter, table, contender, reached_rx, release_tx) = termination_fixture(
        &root,
        config,
        Duration::from_millis(700),
        vec![
            FakeProcessTable::owned(vec![42]),
            FakeProcessTable::owned(Vec::new()),
        ],
    );
    let _drain = adapter.drain_guard();
    let mut release = ReleaseOnDrop(Some(release_tx));
    let pending = await_gated_result(&adapter, &reached_rx, &mut release);
    assert_pending_cleanup(
        &pending,
        "a termination crossing an already-started allowance",
    );
    let first = recorded_deadline(&table, 0);
    wait_until(first);
    assert!(
        Instant::now() >= first,
        "the already-started allowance must elapse before the termination gate releases"
    );
    assert_busy_before_release(&contender);
    release.send();
    adapter.drain();
    assert_eq!(
        table.deadlines().len(),
        2,
        "the overdue initial scan and its rescan must both be recorded"
    );
    let rescan = recorded_deadline(&table, 1);
    assert_eq!(
        rescan, first,
        "an already-started verification allowance must be reused exactly, not renewed"
    );
    assert_eq!(
        measure_on(&adapter).reason().name(),
        "quarantined",
        "an expired started allowance must fail closed and quarantine the adapter"
    );
    assert_eq!(
        measure_on(&contender).reason().name(),
        "busy",
        "a failed expired rescan must keep process-wide admission withheld"
    );
    assert!(
        super::fake::is_empty(root.path()),
        "cleanup must still remove the scratch directory after a failed rescan"
    );
}
