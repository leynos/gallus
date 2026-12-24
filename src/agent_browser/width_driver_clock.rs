//! Injected-clock deadline tests for the supervised case wait.
//!
//! A manual clock proves the caller's pending-deadline path and the supervisor
//! follow the adapter's clock: time advances only when the test moves it, and a
//! delayed dispatch counts against the supervisor's shared launch deadline.

use std::{
    sync::Arc,
    time::{Duration, Instant},
};

use tempfile::TempDir;

use super::{
    cancel_support::{Gate, GatedRunner, READINESS, owned_request, short_config},
    deadline_support::ManualClock,
    fake::{FakeRunner, Mode},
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
        trace::Clock,
    },
    case::{BatchOutcome, CancellationToken, MeasurementFailure, MeasurementOutcome},
};

fn assert_pending_expiry(pending: &MeasurementOutcome) {
    assert!(
        matches!(
            pending.cleanup.as_ref(),
            Some(MeasurementFailure::Cleanup(detail))
                if detail.contains("cleanup is still pending")
        ),
        "the advanced clock must expire the caller wait into a pending outcome: {pending:?}"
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
}

#[test]
fn a_stepping_clock_expires_the_caller_wait_without_sleeping() {
    let root = TempDir::new().expect("the scratch root should exist");
    let inner = FakeRunner::new(Mode::WellFormed(super::well_formed()));
    let (gate, reached, release) = Gate::new(READINESS);
    let runner: Arc<dyn ProcessRunner> = Arc::new(GatedRunner {
        inner: Arc::clone(&inner),
        gate,
    });
    let clock = Arc::new(ManualClock::new());
    let adapter = AgentBrowserAdapter::with_support(
        short_config(&root),
        Support {
            runner,
            processes: Arc::new(FakeProcessTable::new(Vec::new())),
            directories: Arc::new(SystemDirectoryOps),
            clock: Arc::clone(&clock) as Arc<dyn Clock>,
            admission: Arc::new(OpenAdmission),
        },
    );
    let run = CaseRun::start(adapter, owned_request(), CancellationToken::new());
    reached
        .recv_timeout(Duration::from_secs(5))
        .expect("the readiness stage must be reached before the caller wait");

    let started = run.now();
    clock.advance(Duration::from_hours(1));
    let ticks_before = clock.ticks();
    let observed_at = Instant::now();
    let observed = run.wait_until_since(started, Duration::from_secs(5));
    let elapsed = observed_at.elapsed();
    let ticks_after = clock.ticks();
    let supervisor_was_running = !run.is_finished();

    run.cancel();
    release
        .send(())
        .expect("the readiness gate should release after the wait");
    let finished = run.wait_completed_result();

    let pending = observed.into_outcome();
    assert!(
        elapsed < Duration::from_secs(1),
        "wait_until_since must expire through the injected clock without sleeping: took \
         {elapsed:?}"
    );
    assert!(
        ticks_after.saturating_sub(ticks_before) >= 2,
        "wait_until_since must read its deadline and elapsed time from the injected clock: \
         {ticks_before} -> {ticks_after}"
    );
    assert_pending_expiry(&pending);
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

#[test]
fn dispatch_delay_counts_against_the_supervisors_shared_deadline() {
    let root = TempDir::new().expect("the scratch root should exist");
    let runner = FakeRunner::new(Mode::WellFormed(super::well_formed()));
    let admission = Arc::new(SharedAdmission::default());
    let clock = Arc::new(ManualClock::new());
    let adapter = AgentBrowserAdapter::with_support(
        short_config(&root),
        Support {
            runner: Arc::clone(&runner) as Arc<dyn ProcessRunner>,
            processes: Arc::new(FakeProcessTable::new(Vec::new())),
            directories: Arc::new(SystemDirectoryOps),
            clock: Arc::clone(&clock) as Arc<dyn Clock>,
            admission: Arc::clone(&admission) as Arc<dyn Admission>,
        },
    );
    let started = adapter.now();
    clock.advance(Duration::from_secs(1));
    let run = CaseRun::start_at(adapter, owned_request(), CancellationToken::new(), started);
    let outcome = run.wait_completed();
    let result = super::super::render_case_result(&run, &outcome);

    assert_eq!(
        result.reason().name(),
        "timeout",
        "a dispatch delay beyond the launch budget must time out: {result:?}"
    );
    assert_eq!(
        result.reason().detail(),
        Some("dispatch"),
        "the timeout must name the pre-launch dispatch phase: {result:?}"
    );
    assert!(
        outcome.evidence.is_none() && outcome.cleanup.is_none(),
        "an expired launch must acquire no lease and record no cleanup: {outcome:?}"
    );
    assert!(
        runner.records().is_empty(),
        "an expired dispatch must launch no process: {:?}",
        runner.records()
    );
    assert!(
        admission.try_acquire().is_some(),
        "an expired launch must release admission"
    );
    assert!(
        super::fake::is_empty(root.path()),
        "an expired launch must leave no case directory"
    );
}
