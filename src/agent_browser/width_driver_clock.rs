//! Injected-clock deadline tests for the supervised case wait.
//!
//! A stepping clock proves the caller's pending-deadline path follows the
//! adapter's clock rather than reading wall time or sleeping in real time.

use std::{
    sync::{Arc, mpsc},
    thread,
    time::Duration,
};

use rstest::rstest;
use tempfile::TempDir;

use super::{
    cancel_support::{Gate, GatedRunner, READINESS, owned_request, short_config},
    fake::{FakeRunner, Mode},
    support::{FakeProcessTable, SteppingClock},
};
use crate::{
    agent_browser::{
        AgentBrowserAdapter,
        CaseRun,
        Support,
        admission::OpenAdmission,
        fs::SystemDirectoryOps,
        process::ProcessRunner,
        trace::Clock,
    },
    case::{BatchOutcome, CancellationToken, MeasurementFailure},
};

#[rstest]
fn a_stepping_clock_expires_the_caller_wait_without_sleeping() {
    let root = TempDir::new().expect("the scratch root should exist");
    let inner = FakeRunner::new(Mode::WellFormed(super::well_formed()));
    let (gate, reached, release) = Gate::new(READINESS);
    let runner: Arc<dyn ProcessRunner> = Arc::new(GatedRunner {
        inner: Arc::clone(&inner),
        gate,
    });
    let clock = Arc::new(SteppingClock::lagging(
        Duration::from_secs(10),
        Duration::from_secs(3600),
    ));
    let waiter_clock = Arc::clone(&clock);
    let injected: Arc<dyn Clock> = clock;
    let adapter = AgentBrowserAdapter::with_support(
        short_config(&root),
        Support {
            runner,
            processes: Arc::new(FakeProcessTable::new(Vec::new())),
            directories: Arc::new(SystemDirectoryOps),
            clock: injected,
            admission: Arc::new(OpenAdmission),
        },
    );
    let run = CaseRun::start(adapter, owned_request(), CancellationToken::new());
    reached
        .recv_timeout(Duration::from_secs(5))
        .expect("the readiness stage must be reached before the caller wait");

    let (observed_tx, observed_rx) = mpsc::channel();
    let waiter_run = run.clone();
    let waiter = thread::spawn(move || {
        let ticks_before = waiter_clock.ticks();
        let pending = waiter_run.wait_until(Duration::from_millis(100));
        let ticks_after = waiter_clock.ticks();
        observed_tx
            .send((pending, ticks_before, ticks_after))
            .expect("the wait observation should be received");
    });
    let received = observed_rx.recv_timeout(Duration::from_secs(2));
    let supervisor_was_running = !run.is_finished();

    run.cancel();
    release.send(()).expect("the readiness gate should release");
    let finished = run.wait_completed_result();
    waiter
        .join()
        .expect("the wait thread should finish after cleanup");

    let (pending, ticks_before, ticks_after) = received.unwrap_or_else(|error| {
        panic!("wait_until must expire using the injected clock without blocking: {error}")
    });
    assert!(
        ticks_after.saturating_sub(ticks_before) >= 3,
        "wait_until must read its deadline and elapsed time from the injected clock: \
         {ticks_before} -> {ticks_after}"
    );
    assert!(
        matches!(
            pending.cleanup.as_ref(),
            Some(MeasurementFailure::Cleanup(detail))
                if detail.contains("cleanup is still pending")
        ),
        "the stepping clock must expire the caller wait into a pending outcome: {pending:?}"
    );
    assert!(
        pending.measurement.is_none() && pending.failure.is_none(),
        "an unfinished readiness wait has no completed measurement or stage failure: {pending:?}"
    );
    assert_eq!(
        pending.evidence.as_ref().map(|evidence| evidence.batch),
        Some(BatchOutcome::Unobserved),
        "the pending report must retain the unobserved lease evidence: {pending:?}"
    );
    assert!(
        supervisor_was_running,
        "a pending caller wait must leave the supervisor owning cleanup"
    );
    assert_eq!(
        finished.reason().name(),
        "cancelled",
        "the supervisor must finish with cancellation after the gate releases: {finished:?}"
    );
}
