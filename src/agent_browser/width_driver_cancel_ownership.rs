//! Admission, deadline, and delayed-removal ownership tests for `CaseRun`.
//!
//! These tests share the gated runner and directory seams from
//! [`super::cancel`], and observe that a deadline return keeps the admission
//! slot held until cleanup verifies, that a failed late cleanup quarantines
//! the slot, and that a removal blocked past the deadline stays under
//! supervisor ownership until it finishes.

use std::{
    sync::{Arc, mpsc},
    time::{Duration, Instant},
};

use tempfile::TempDir;

use super::{
    cancel_support::{
        CLOSE,
        Gate,
        GatedRunner,
        READINESS,
        gated_adapter,
        measure_on,
        owned_request,
        short_config,
    },
    support::FakeProcessTable,
};
use crate::{
    agent_browser::{
        AgentBrowserAdapter,
        CaseRun,
        Support,
        admission::{Admission, OpenAdmission, SharedAdmission},
        fs::SystemDirectoryOps,
        process::ProcessRunner,
        trace::SystemClock,
        width_driver::fake::{FakeRunner, Mode},
    },
    case::{CancellationToken, CaseStatus},
};

#[test]
fn a_deadline_return_keeps_admission_until_cleanup_verifies() {
    let root = TempDir::new().expect("the scratch root should exist");
    let inner = FakeRunner::new(Mode::WellFormed(super::well_formed()));
    let (gate, reached, release) = Gate::new(CLOSE);
    let runner: Arc<dyn ProcessRunner> = Arc::new(GatedRunner {
        inner: Arc::clone(&inner),
        gate,
    });
    let admission = Arc::new(SharedAdmission::default());
    let adapter = gated_adapter(
        runner,
        Arc::clone(&admission) as Arc<dyn Admission>,
        short_config(&root),
    );
    let contender = gated_adapter(
        Arc::clone(&inner) as Arc<dyn ProcessRunner>,
        Arc::clone(&admission) as Arc<dyn Admission>,
        short_config(&root),
    );
    let run = CaseRun::start(adapter, owned_request(), CancellationToken::new());
    reached
        .recv_timeout(Duration::from_secs(5))
        .expect("the close stage must be reached");
    let deadline_result = run.wait_until_result(Duration::from_millis(400));
    assert_pending_cleanup_deadline(&deadline_result);
    assert_eq!(
        measure_on(&contender).reason().name(),
        "busy",
        "admission must remain held while cleanup is pending"
    );
    release.send(()).expect("the close gate should release");
    let finished = run.wait_completed_result();
    assert_eq!(
        finished.status(),
        CaseStatus::Passed,
        "verified cleanup must allow the passing measurement: {finished:?}"
    );
    assert_eq!(
        measure_on(&contender).status(),
        CaseStatus::Passed,
        "the slot must be reusable after verified cleanup"
    );
    assert!(
        super::fake::is_empty(root.path()),
        "the delayed cleanup must remove the scratch directory"
    );
}

/// Asserts a deadline return reports pending cleanup with the measured width.
fn assert_pending_cleanup_deadline(deadline_result: &crate::case::CaseResult) {
    assert_eq!(
        deadline_result.status(),
        CaseStatus::Error,
        "an unfinished cleanup must not claim success: {deadline_result:?}"
    );
    assert_eq!(
        deadline_result.reason().name(),
        "cleanup",
        "the pending cleanup must be reported: {deadline_result:?}"
    );
    assert!(
        deadline_result
            .reason()
            .detail()
            .is_some_and(|detail| detail.contains("pending")),
        "the pending deadline detail must be explicit: {deadline_result:?}"
    );
    assert_eq!(
        deadline_result.measured(),
        Some(720),
        "the pending deadline report must retain the completed measurement: {deadline_result:?}"
    );
}

#[test]
fn a_failed_late_cleanup_quarantines_the_slot() {
    let root = TempDir::new().expect("the scratch root should exist");
    let inner = FakeRunner::with_close_failure(Mode::WellFormed(super::well_formed()));
    let (gate, reached, release) = Gate::new(CLOSE);
    let runner: Arc<dyn ProcessRunner> = Arc::new(GatedRunner {
        inner: Arc::clone(&inner),
        gate,
    });
    let admission = Arc::new(SharedAdmission::default());
    let adapter = gated_adapter(
        runner,
        Arc::clone(&admission) as Arc<dyn Admission>,
        short_config(&root),
    );
    let run = CaseRun::start(adapter.clone(), owned_request(), CancellationToken::new());
    reached
        .recv_timeout(Duration::from_secs(5))
        .expect("the close stage must be reached");
    let pending = run.wait_until_result(Duration::from_millis(400));
    assert_eq!(
        pending.reason().name(),
        "cleanup",
        "the pending cleanup must be reported at the deadline: {pending:?}"
    );
    release.send(()).expect("the close gate should release");
    let finished = run.wait_completed_result();
    assert_eq!(
        finished.reason().name(),
        "cleanup",
        "a failed late cleanup must remain a cleanup failure: {finished:?}"
    );
    let next = measure_on(&adapter);
    assert_eq!(
        next.reason().name(),
        "quarantined",
        "a failed late cleanup must quarantine the slot: {next:?}"
    );
    drop(inner);
    drop(admission);
}

/// A cancellation requested while the graceful close is already running stops
/// that close promptly, so cleanup proceeds to verification without waiting
/// for the ordinary close budget and without misreporting the interrupted
/// close as a cleanup failure.
#[test]
fn a_close_in_flight_observes_a_later_cancellation() {
    let root = TempDir::new().expect("the scratch root should exist");
    let inner = FakeRunner::new(Mode::WellFormed(super::well_formed()));
    let (gate, reached, _release) = Gate::new(CLOSE);
    let runner: Arc<dyn ProcessRunner> = Arc::new(GatedRunner {
        inner: Arc::clone(&inner),
        gate,
    });
    let adapter = gated_adapter(runner, Arc::new(OpenAdmission), short_config(&root));
    let token = CancellationToken::new();
    let run = CaseRun::start(adapter, owned_request(), token.clone());
    reached
        .recv_timeout(Duration::from_secs(5))
        .expect("the close stage must be reached");
    let cancelled_at = Instant::now();
    token.cancel();
    let finished = run.wait_completed_result();
    assert!(
        cancelled_at.elapsed() < Duration::from_secs(1),
        "a close already running must observe a later cancellation promptly, took {:?}",
        cancelled_at.elapsed()
    );
    assert_eq!(
        finished.status(),
        CaseStatus::Passed,
        "a completed measurement survives an interrupted close: {finished:?}"
    );
    assert_eq!(
        finished.measured(),
        Some(720),
        "the measured width must be retained: {finished:?}"
    );
}

#[test]
fn cleanup_started_after_cancellation_gives_close_no_cancellation_token() {
    let root = TempDir::new().expect("the scratch root should exist");
    let inner = FakeRunner::new(Mode::WellFormed(super::well_formed()));
    let (gate, reached, release) = Gate::new(READINESS);
    let runner: Arc<dyn ProcessRunner> = Arc::new(GatedRunner {
        inner: Arc::clone(&inner),
        gate,
    });
    let adapter = gated_adapter(runner, Arc::new(OpenAdmission), short_config(&root));
    let token = CancellationToken::new();
    let run = CaseRun::start(adapter, owned_request(), token.clone());
    reached
        .recv_timeout(Duration::from_secs(5))
        .expect("the readiness stage must be reached");
    token.cancel();
    release.send(()).ok();
    let finished = run.wait_completed_result();
    assert_eq!(
        finished.reason().name(),
        "cancelled",
        "the cancelled case must keep its cancellation reason: {finished:?}"
    );
    let records = inner.records();
    let close = records
        .iter()
        .find(|record| {
            record
                .arguments
                .iter()
                .any(|argument| argument == std::ffi::OsStr::new("close"))
        })
        .expect("the cancelled case must still attempt a graceful close");
    assert_eq!(
        close.cancellation_set, None,
        "cleanup started after cancellation must give close no cancellation token so it is not \
         cut short: {close:?}"
    );
}

#[test]
fn drain_waits_for_an_outstanding_supervisor_to_finish_cleanup() {
    let root = TempDir::new().expect("the scratch root should exist");
    let inner = FakeRunner::new(Mode::WellFormed(super::well_formed()));
    let (gate, reached, release) = Gate::new(CLOSE);
    let runner: Arc<dyn ProcessRunner> = Arc::new(GatedRunner {
        inner: Arc::clone(&inner),
        gate,
    });
    let adapter = gated_adapter(runner, Arc::new(OpenAdmission), short_config(&root));
    let run = CaseRun::start(adapter.clone(), owned_request(), CancellationToken::new());
    reached
        .recv_timeout(Duration::from_secs(5))
        .expect("the close stage must be reached");
    let (started_tx, started_rx) = mpsc::channel();
    let (done_tx, done_rx) = mpsc::channel();
    let draining = adapter.clone();
    let drainer = std::thread::spawn(move || {
        started_tx
            .send(())
            .expect("the drain thread start signal should be received");
        draining.drain();
        done_tx
            .send(())
            .expect("the drain completion signal should be received");
    });
    started_rx
        .recv_timeout(Duration::from_secs(5))
        .expect("the drain thread must start");
    assert!(
        matches!(
            done_rx.recv_timeout(Duration::from_millis(100)),
            Err(mpsc::RecvTimeoutError::Timeout)
        ),
        "drain must wait while the close gate holds the supervisor's cleanup"
    );
    release.send(()).expect("the close gate should release");
    done_rx
        .recv_timeout(Duration::from_secs(5))
        .expect("drain must return once cleanup verifies");
    drainer.join().expect("the drain thread should finish");
    let finished = run.wait_completed_result();
    assert_eq!(
        finished.status(),
        CaseStatus::Passed,
        "the drained supervisor must finish its case cleanly: {finished:?}"
    );
    assert!(
        super::fake::is_empty(root.path()),
        "the drained supervisor must remove the scratch directory"
    );
}

#[test]
fn unverified_cleanup_withholds_process_wide_admission() {
    let root = TempDir::new().expect("the scratch root should exist");
    let admission = Arc::new(SharedAdmission::default());
    let table = Arc::new(FakeProcessTable::new(vec![
        Ok(FakeProcessTable::owned(vec![42])),
        Ok(FakeProcessTable::owned(vec![42])),
    ]));
    let runner: Arc<dyn ProcessRunner> = FakeRunner::new(Mode::WellFormed(super::well_formed()));
    let adapter = AgentBrowserAdapter::with_support(
        short_config(&root),
        Support {
            runner,
            processes: table,
            directories: Arc::new(SystemDirectoryOps),
            clock: Arc::new(SystemClock),
            admission: Arc::clone(&admission) as Arc<dyn Admission>,
        },
    );
    let failed = measure_on(&adapter);
    assert_eq!(
        failed.reason().name(),
        "cleanup",
        "a surviving owned process must be a cleanup failure: {failed:?}"
    );
    assert!(
        failed
            .reason()
            .detail()
            .is_some_and(|detail| detail.contains("survived close")),
        "the surviving process must be reported as unverified cleanup: {failed:?}"
    );
    let quarantined = measure_on(&adapter);
    assert_eq!(
        quarantined.reason().name(),
        "quarantined",
        "the same adapter must report quarantine rather than busy: {quarantined:?}"
    );
    let contender = gated_adapter(
        FakeRunner::new(Mode::WellFormed(super::well_formed())) as Arc<dyn ProcessRunner>,
        Arc::clone(&admission) as Arc<dyn Admission>,
        short_config(&root),
    );
    let busy = measure_on(&contender);
    assert_eq!(
        busy.reason().name(),
        "busy",
        "unverified cleanup must keep process-wide admission withheld: {busy:?}"
    );
}
