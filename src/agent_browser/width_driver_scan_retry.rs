//! Survivor-scan retry tests for cleanup crossing the whole-case deadline.
//!
//! A deadline-truncated initial survivor scan receives one fresh bounded
//! allowance so an owned survivor is found and terminated before cleanup
//! finishes. A second truncation still fails closed and withholds admission.

use std::{
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

use tempfile::TempDir;

use super::{
    cancel_support::{gated_adapter, measure_on, owned_request, short_config},
    deadline_support::ManualClock,
    fake::{FakeRunner, Mode},
};
use crate::{
    agent_browser::{
        AgentBrowserAdapter,
        CaseRun,
        Support,
        admission::{Admission, SharedAdmission},
        fs::SystemDirectoryOps,
        ownership::{CaseOwnership, OwnershipScan, ProcessTable, SCAN_DEADLINE_ERROR},
        process::ProcessRunner,
        trace::Clock,
    },
    case::{CancellationToken, CaseStatus},
};

/// A process table that truncates its first scan at the case deadline.
struct TruncatedScanTable {
    clock: Arc<ManualClock>,
    scans_left: usize,
    events: Mutex<Vec<String>>,
    deadlines: Mutex<Vec<Option<Instant>>>,
}

impl TruncatedScanTable {
    fn new(clock: Arc<ManualClock>, scans_left: usize) -> Self {
        Self {
            clock,
            scans_left,
            events: Mutex::new(Vec::new()),
            deadlines: Mutex::new(Vec::new()),
        }
    }

    fn deadlines(&self) -> Vec<Option<Instant>> {
        self.deadlines
            .lock()
            .map_or_else(|_| Vec::new(), |deadlines| deadlines.clone())
    }

    fn events(&self) -> Vec<String> {
        self.events
            .lock()
            .map_or_else(|_| Vec::new(), |events| events.clone())
    }
}

impl ProcessTable for TruncatedScanTable {
    fn scan(&self, _ownership: &CaseOwnership) -> Result<OwnershipScan, String> {
        Ok(OwnershipScan::default())
    }

    fn scan_before(
        &self,
        _ownership: &CaseOwnership,
        deadline: Option<Instant>,
        _clock: &dyn Clock,
    ) -> Result<OwnershipScan, String> {
        if let Ok(mut events) = self.events.lock() {
            events.push("scan".to_owned());
        }
        let index = self.deadlines.lock().map_or(0, |mut deadlines| {
            let index = deadlines.len();
            deadlines.push(deadline);
            index
        });
        if index == 0 {
            // The first walk crosses the original whole-case deadline while
            // classifying a process, so it reports truncation.
            self.clock.advance(Duration::from_secs(1));
            return Err(SCAN_DEADLINE_ERROR.to_owned());
        }
        if index < self.scans_left {
            return Err(SCAN_DEADLINE_ERROR.to_owned());
        }
        if index == self.scans_left {
            return Ok(OwnershipScan {
                owned: vec![42],
                unverified: Vec::new(),
            });
        }
        Ok(OwnershipScan::default())
    }

    fn terminate(&self, processes: &[u32], _grace: Duration) -> Result<(), String> {
        if let Ok(mut events) = self.events.lock() {
            events.push(format!("terminate:{processes:?}"));
        }
        Ok(())
    }
}

/// Runs one supervised case to completion, independent of the caller deadline.
fn run_case(adapter: &AgentBrowserAdapter) -> crate::case::CaseResult {
    let run = CaseRun::start(adapter.clone(), owned_request(), CancellationToken::new());
    run.wait_completed_result()
}

/// Builds an adapter with a manual clock and a scripted truncating table.
fn retry_fixture(
    scans_left: usize,
) -> (
    AgentBrowserAdapter,
    Arc<TruncatedScanTable>,
    Arc<SharedAdmission>,
    TempDir,
) {
    let root = TempDir::new().expect("the scratch root should exist");
    let clock = Arc::new(ManualClock::new());
    let table = Arc::new(TruncatedScanTable::new(Arc::clone(&clock), scans_left));
    let admission = Arc::new(SharedAdmission::default());
    let adapter = AgentBrowserAdapter::with_support(
        short_config(&root),
        Support {
            runner: FakeRunner::new(Mode::WellFormed(super::well_formed())),
            processes: Arc::clone(&table) as Arc<dyn ProcessTable>,
            directories: Arc::new(SystemDirectoryOps),
            clock: Arc::clone(&clock) as Arc<dyn Clock>,
            admission: Arc::clone(&admission) as Arc<dyn Admission>,
        },
    );
    (adapter, table, admission, root)
}

#[test]
fn a_truncated_initial_scan_retries_and_terminates_the_owned_survivor() {
    let (adapter, table, _admission, root) = retry_fixture(1);
    let result = run_case(&adapter);
    assert_eq!(
        result.status(),
        CaseStatus::Passed,
        "the retried scan must terminate the survivor and verify cleanup: {result:?}"
    );
    assert_eq!(
        table.events(),
        vec![
            "scan".to_owned(),
            "scan".to_owned(),
            "terminate:[42]".to_owned(),
            "scan".to_owned(),
        ],
        "cleanup must retry before terminating the owned survivor and rescanning"
    );
    let deadlines = table.deadlines();
    assert_eq!(
        deadlines.len(),
        3,
        "the truncated scan and its two verification scans must record deadlines: {deadlines:?}"
    );
    let first = deadlines
        .first()
        .copied()
        .flatten()
        .expect("the first scan must record the original deadline");
    let second = deadlines
        .get(1)
        .copied()
        .flatten()
        .expect("the retry must record the fresh deadline");
    let third = deadlines
        .get(2)
        .copied()
        .flatten()
        .expect("the post-termination rescan must record a deadline");
    assert!(
        second > first,
        "the retry must run under a fresh bounded allowance after the original deadline: \
         {deadlines:?}"
    );
    assert_eq!(
        third, second,
        "the post-termination rescan must reuse the retry allowance exactly: {deadlines:?}"
    );
    assert!(
        super::fake::is_empty(root.path()),
        "cleanup must remove the scratch directory after the retried scan verifies"
    );
}

#[test]
fn a_retry_that_is_truncated_again_fails_closed_without_terminating() {
    let (adapter, table, admission, root) = retry_fixture(2);
    let result = run_case(&adapter);
    assert_eq!(
        result.reason().name(),
        "cleanup",
        "a second truncated scan must remain a cleanup failure: {result:?}"
    );
    assert!(
        result
            .reason()
            .detail()
            .is_some_and(|detail| detail.contains("cannot inspect owned processes")),
        "the second truncation must report the uninspectable table: {result:?}"
    );
    assert_eq!(
        table.events(),
        vec!["scan".to_owned(), "scan".to_owned()],
        "a second truncated scan must not invent termination work"
    );
    assert_eq!(
        table.deadlines().len(),
        2,
        "the retry must be bounded by one fresh allowance, with no third scan: {:?}",
        table.deadlines()
    );
    let contender = gated_adapter(
        FakeRunner::new(Mode::WellFormed(super::well_formed())) as Arc<dyn ProcessRunner>,
        Arc::clone(&admission) as Arc<dyn Admission>,
        short_config(&root),
    );
    assert_eq!(
        measure_on(&contender).reason().name(),
        "busy",
        "a failed retried scan must keep process-wide admission withheld"
    );
    assert_eq!(
        measure_on(&adapter).reason().name(),
        "quarantined",
        "a failed retried scan must quarantine the adapter"
    );
    assert!(
        super::fake::is_empty(root.path()),
        "cleanup must still remove the scratch directory after the failed retry"
    );
}
