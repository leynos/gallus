//! Caller-snapshot tests for cleanup evidence published before telemetry.
//!
//! A supervisor publishes its completed cleanup outcome before emitting
//! quarantine telemetry. If that telemetry blocks, a deadline observation and
//! an interrupt snapshot must still report the known cleanup failure while
//! keeping the unfinished ownership handoff explicit.

use std::{
    sync::{Arc, Mutex, mpsc},
    time::Duration,
};

use tempfile::TempDir;
use tracing::{
    Event,
    Metadata,
    Subscriber,
    field::{Field, Visit},
    span::{Attributes, Id, Record},
    subscriber::set_global_default,
};

use super::{
    cancel_support::{owned_request, short_config},
    fake::{FakeRunner, Mode},
    metrics::run_isolated_children,
    support::FakeProcessTable,
};
use crate::{
    agent_browser::{
        AgentBrowserAdapter,
        CaseRun,
        Support,
        admission::{Admission, SharedAdmission},
        fs::SystemDirectoryOps,
        ownership::ProcessTable,
        trace::SystemClock,
    },
    case::{CancellationToken, CaseResult, CaseStatus},
};

/// A tracing subscriber that blocks the supervisor on the quarantine warning.
struct BlockingQuarantineSubscriber {
    reached: mpsc::Sender<()>,
    release: Mutex<Option<mpsc::Receiver<()>>>,
}

impl BlockingQuarantineSubscriber {
    /// Blocks the supervisor once when the quarantine warning is emitted.
    fn block_once(&self) {
        if self.reached.send(()).is_err() {
            return;
        }
        let Ok(mut guard) = self.release.lock() else {
            return;
        };
        let Some(waiter) = guard.take() else {
            return;
        };
        let _released = waiter.recv_timeout(Duration::from_secs(5));
    }
}

impl Subscriber for BlockingQuarantineSubscriber {
    fn enabled(&self, _metadata: &Metadata<'_>) -> bool { true }

    fn new_span(&self, _span: &Attributes<'_>) -> Id { Id::from_u64(1) }

    fn record(&self, _span: &Id, _values: &Record<'_>) {}

    fn record_follows_from(&self, _span: &Id, _follows: &Id) {}

    fn event(&self, event: &Event<'_>) {
        let mut visitor = MessageVisitor::default();
        event.record(&mut visitor);
        if visitor
            .message
            .contains("browser adapter entered quarantine")
        {
            self.block_once();
        }
    }

    fn enter(&self, _span: &Id) {}

    fn exit(&self, _span: &Id) {}
}

/// Captures the formatted event message for the blocking subscriber.
#[derive(Default)]
struct MessageVisitor {
    message: String,
}

impl Visit for MessageVisitor {
    fn record_debug(&mut self, field: &Field, value: &dyn std::fmt::Debug) {
        if field.name() == "message" {
            self.message = format!("{value:?}");
        }
    }
}

/// Asserts a snapshot still carries the known survivor cleanup failure.
fn assert_known_cleanup(result: &CaseResult, context: &str, expects_pending: bool) {
    assert_eq!(
        result.status(),
        CaseStatus::Error,
        "{context} must remain an error result: {result:?}"
    );
    let detail = result
        .reason()
        .detail()
        .or_else(|| {
            result
                .subordinate()
                .iter()
                .find(|reason| reason.name() == "cleanup")
                .and_then(|reason| reason.detail())
        })
        .unwrap_or_default();
    assert!(
        detail.contains("owned processes survived close"),
        "{context} must report the known survivor cleanup failure: {result:?}"
    );
    if expects_pending {
        assert!(
            detail.contains("cleanup is still pending"),
            "{context} must keep the unfinished deadline handoff explicit: {result:?}"
        );
    }
}

/// Builds a blocking-telemetry fixture and returns its channel endpoints.
fn install_blocking_subscriber() -> (mpsc::Sender<()>, mpsc::Receiver<()>) {
    let (reached_tx, reached_rx) = mpsc::channel();
    let (release_tx, release_rx) = mpsc::channel();
    set_global_default(BlockingQuarantineSubscriber {
        reached: reached_tx,
        release: Mutex::new(Some(release_rx)),
    })
    .expect("the isolated child should install its tracing subscriber");
    // Keeping the sender alive ensures the subscriber can block once.
    (release_tx, reached_rx)
}

/// Asserts the deadline, expiry and interrupt snapshots retain the cleanup.
fn assert_blocked_snapshots(run: &CaseRun) {
    let deadline = run.wait_until_result(Duration::ZERO);
    assert_known_cleanup(&deadline, "the deadline observation", true);
    assert_eq!(
        deadline.measured(),
        Some(720),
        "the deadline snapshot must retain the completed measurement: {deadline:?}"
    );
    let expired = crate::agent_browser::render_case_result(
        run,
        &run.expire_wait(Duration::from_millis(77)).into_outcome(),
    );
    assert_known_cleanup(&expired, "the polling expiry observation", true);
    assert_interrupt_handoff(run);
}

/// Asserts the interrupt snapshot keeps the cleanup failure and handoff state.
fn assert_interrupt_handoff(run: &CaseRun) {
    let interrupt = run
        .cancellation_outcome()
        .expect("a leased run must expose an interrupt snapshot");
    let cleanup = interrupt
        .cleanup
        .as_ref()
        .expect("the interrupt snapshot must include the published cleanup failure");
    let detail = cleanup.to_string();
    assert!(
        detail.contains("owned processes survived close"),
        "the interrupt snapshot must include the known cleanup failure: {detail}"
    );
    assert!(
        detail.contains("cleanup ownership handoff remains unfinished"),
        "the interrupt snapshot must still report the unfinished handoff: {detail}"
    );
}

/// Runs the blocking telemetry scenario in an isolated child process.
fn handoff_snapshot_scenario() {
    let (release_tx, reached_rx) = install_blocking_subscriber();
    let root = TempDir::new().expect("the scratch root should exist");
    let admission = Arc::new(SharedAdmission::default());
    let table = Arc::new(FakeProcessTable::new(vec![
        Ok(FakeProcessTable::owned(vec![42])),
        Ok(FakeProcessTable::owned(vec![42])),
    ]));
    let adapter = AgentBrowserAdapter::with_support(
        short_config(&root),
        Support {
            runner: FakeRunner::new(Mode::WellFormed(super::well_formed())),
            processes: table as Arc<dyn ProcessTable>,
            directories: Arc::new(SystemDirectoryOps),
            clock: Arc::new(SystemClock),
            admission: Arc::clone(&admission) as Arc<dyn Admission>,
        },
    );
    let run = CaseRun::start(adapter.clone(), owned_request(), CancellationToken::new());
    reached_rx
        .recv_timeout(Duration::from_secs(5))
        .expect("the supervisor must reach quarantine telemetry after publication");
    assert!(
        !run.is_finished(),
        "the blocked telemetry must leave the supervisor unfinished"
    );
    assert_blocked_snapshots(&run);
    release_tx
        .send(())
        .expect("the quarantine telemetry gate should release");
    let finished = run.wait_completed_result();
    assert_known_cleanup(&finished, "the completed result", false);
    assert!(
        admission.try_acquire().is_none(),
        "the unverified cleanup must keep process-wide admission withheld"
    );
}

/// Runs the blocking telemetry scenario in a fresh process so its global
/// subscriber is isolated from other tests.
#[test]
fn caller_snapshots_keep_cleanup_evidence_published_before_telemetry() {
    run_isolated_children(&[
        "agent_browser::width_driver::handoff_snapshot::handoff_snapshot_isolated_child",
    ]);
}

/// The ignored child scenario for the blocked-telemetry snapshot regression.
#[test]
#[ignore = "isolated child scenario for \
            caller_snapshots_keep_cleanup_evidence_published_before_telemetry"]
fn handoff_snapshot_isolated_child() { handoff_snapshot_scenario(); }
