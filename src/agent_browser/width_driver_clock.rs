//! Injected-clock deadline tests for the supervised case wait.
//!
//! A stepping clock proves the caller's pending-deadline path follows the
//! adapter's clock rather than reading wall time or sleeping in real time.

use std::{sync::Arc, time::Duration};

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
    let clock = Arc::new(SteppingClock::new(Duration::from_secs(10)));
    let stepping = Arc::clone(&clock);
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

    let ticks_before = stepping.ticks();
    let pending = run.wait_until(Duration::from_millis(100));
    let ticks_after = stepping.ticks();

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
        !run.is_finished(),
        "a pending caller wait must leave the supervisor owning cleanup"
    );

    run.cancel();
    release.send(()).expect("the readiness gate should release");
    let finished = run.wait_completed_result();
    assert_eq!(
        finished.reason().name(),
        "cancelled",
        "the supervisor must finish with cancellation after the gate releases: {finished:?}"
    );
}
