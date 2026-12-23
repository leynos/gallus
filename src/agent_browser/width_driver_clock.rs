//! Injected-clock deadline tests for the supervised case wait.
//!
//! A stepping clock proves the caller's pending-deadline path follows the
//! adapter's clock rather than reading wall time or sleeping in real time.

use std::{
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
        mpsc,
    },
    thread,
    time::{Duration, Instant},
};

use rstest::rstest;
use tempfile::TempDir;

use super::{
    cancel_support::{Gate, GatedRunner, READINESS, measure_on, owned_request, short_config},
    fake::{FakeRunner, Mode},
    support::{FakeProcessTable, SteppingClock},
};
use crate::{
    agent_browser::{
        AgentBrowserAdapter,
        AgentBrowserConfig,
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
        let observed = waiter_run.wait_until(Duration::from_millis(100));
        let ticks_after = waiter_clock.ticks();
        observed_tx
            .send((observed.into_outcome(), ticks_before, ticks_after))
            .expect("the wait observation should be received");
    });
    let received = observed_rx.recv_timeout(Duration::from_secs(2));
    let supervisor_was_running = !run.is_finished();

    run.cancel();
    // Cancellation may already have released the gate and completed cleanup,
    // dropping the receiver; a disconnected release channel is harmless.
    let _ = release.send(()).ok();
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

/// A clock whose first observation is the caller's start and whose later
/// observations jump an hour ahead, modelling dispatch time that must count
/// against the caller's whole-case budget.
struct JumpingClock {
    base: Instant,
    ticks: AtomicU64,
}

impl JumpingClock {
    fn new() -> Self {
        Self {
            base: Instant::now(),
            ticks: AtomicU64::new(0),
        }
    }
}

impl Clock for JumpingClock {
    fn now(&self) -> Instant {
        let tick = self.ticks.fetch_add(1, Ordering::Relaxed);
        if tick == 0 {
            self.base
        } else {
            self.base + Duration::from_secs(3600)
        }
    }
}

#[rstest]
fn measure_counts_dispatch_time_against_the_caller_budget() {
    let root = TempDir::new().expect("the scratch root should exist");
    let inner = FakeRunner::new(Mode::WellFormed(super::well_formed()));
    let (gate, reached, release) = Gate::new(READINESS);
    let runner: Arc<dyn ProcessRunner> = Arc::new(GatedRunner {
        inner: Arc::clone(&inner),
        gate,
    });
    let adapter = AgentBrowserAdapter::with_support(
        AgentBrowserConfig::new(
            PathBuf::from("/usr/bin/agent-browser"),
            root.path().to_path_buf(),
        ),
        Support {
            runner,
            processes: Arc::new(FakeProcessTable::new(Vec::new())),
            directories: Arc::new(SystemDirectoryOps),
            clock: Arc::new(JumpingClock::new()),
            admission: Arc::new(OpenAdmission),
        },
    );
    let (result_tx, result_rx) = mpsc::channel();
    std::thread::scope(|scope| {
        let handle = scope.spawn(|| {
            let outcome = measure_on(&adapter);
            if result_tx.send(outcome).is_err() {
                // The test stopped listening; its assertions report the result.
            }
        });
        reached
            .recv_timeout(Duration::from_secs(5))
            .expect("the readiness stage must be reached before the dispatch deadline expires");
        let received = result_rx.recv_timeout(Duration::from_secs(2));
        release
            .send(())
            .expect("the readiness gate should release after the caller wait");
        handle.join().expect("the measure thread should finish");
        let outcome = received.unwrap_or_else(|error| {
            panic!("measure must count dispatch time in the caller deadline: {error}")
        });
        assert_eq!(
            outcome.reason().name(),
            "cleanup",
            "dispatch time must expire the caller wait into a pending result: {outcome:?}"
        );
        assert!(
            outcome
                .reason()
                .detail()
                .is_some_and(|detail| detail.contains("pending")),
            "the dispatch-expired result must report pending cleanup: {outcome:?}"
        );
    });
    adapter.drain();
    assert!(
        super::fake::is_empty(root.path()),
        "the supervisor must finish cleanup after the caller wait returns"
    );
}
