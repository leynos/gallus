//! Bounded telemetry tests for cancellation and pending-cleanup transitions.
//!
//! The tests exercise the emitted events through a real tracing subscriber and
//! assert that cancellation and pending waits carry their bounded identity and
//! stage context without relying on private helper-only observations.

use std::{
    sync::{Arc, Mutex, mpsc},
    time::Duration,
};

use tempfile::TempDir;

use super::{
    cancel_support::{Gate, GatedRunner, READINESS, gated_adapter, owned_request, short_config},
    fake::{FakeRunner, Mode},
};
use crate::{
    agent_browser::{
        CaseRun,
        admission::OpenAdmission,
        process::{ProcessOutput, ProcessRunner, ProcessSpec},
    },
    case::{CancellationToken, MeasurementFailure},
};

/// A runner that lets the test cancel after readiness completes but before the
/// probe stage starts, exposing the stage-boundary cancellation path.
struct CancelAtReadinessRunner {
    inner: Arc<FakeRunner>,
    reached: mpsc::Sender<()>,
    release: Mutex<mpsc::Receiver<()>>,
}

impl ProcessRunner for CancelAtReadinessRunner {
    fn run(&self, spec: &ProcessSpec) -> Result<ProcessOutput, MeasurementFailure> {
        if super::support::stage_of(spec) == "readiness" {
            let _ = self.reached.send(()).ok();
            let receiver = self.release.lock().map_err(|_| {
                MeasurementFailure::Transport("cancel gate lock poisoned".to_owned())
            })?;
            receiver.recv().map_err(|_| {
                MeasurementFailure::Transport("cancel gate disconnected".to_owned())
            })?;
        }
        self.inner.run(spec)
    }
}

#[tracing_test::traced_test]
#[test]
fn a_pending_wait_expiry_warns_with_cleanup_pending_context() {
    let root = TempDir::new().expect("the scratch root should exist");
    let inner = FakeRunner::new(Mode::WellFormed(super::well_formed()));
    let (gate, reached, release) = Gate::new(READINESS);
    let runner: Arc<dyn ProcessRunner> = Arc::new(GatedRunner {
        inner: Arc::clone(&inner),
        gate,
    });
    let adapter = gated_adapter(runner, Arc::new(OpenAdmission), short_config(&root));
    let run = CaseRun::start(adapter, owned_request(), CancellationToken::new());
    reached
        .recv_timeout(Duration::from_secs(5))
        .expect("the readiness stage must be reached");
    let pending = run.wait_until_result(Duration::ZERO);
    assert_eq!(
        pending.reason().name(),
        "cleanup",
        "a pending deadline report must carry the cleanup-pending reason: {pending:?}"
    );
    run.cancel();
    let finished = run.wait_completed_result();
    assert_eq!(
        finished.reason().name(),
        "cancelled",
        "the supervisor must still finish with the cancellation reason: {finished:?}"
    );
    assert!(
        logs_contain("browser case wait expired while cleanup remained pending"),
        "a pending wait expiry must emit a warning event"
    );
    assert!(
        logs_contain("category=\"cleanup_pending\""),
        "the pending wait warning must carry the cleanup_pending category"
    );
    assert!(
        logs_contain("elapsed_ms="),
        "the pending wait warning must record elapsed time"
    );
    assert!(
        logs_contain("adapter_id=") && logs_contain("generation="),
        "the pending wait warning must carry adapter and generation identity"
    );
    drop(release);
}

#[tracing_test::traced_test]
#[test]
fn cancellation_at_a_stage_boundary_emits_the_stage_name() {
    let root = TempDir::new().expect("the scratch root should exist");
    let inner = FakeRunner::new(Mode::WellFormed(super::well_formed()));
    let (reached_tx, reached_rx) = mpsc::channel();
    let (release_tx, release_rx) = mpsc::channel();
    let runner: Arc<dyn ProcessRunner> = Arc::new(CancelAtReadinessRunner {
        inner: Arc::clone(&inner),
        reached: reached_tx,
        release: Mutex::new(release_rx),
    });
    let adapter = gated_adapter(runner, Arc::new(OpenAdmission), short_config(&root));
    let run = CaseRun::start(adapter, owned_request(), CancellationToken::new());
    reached_rx
        .recv_timeout(Duration::from_secs(5))
        .expect("the readiness stage must start before cancellation");
    run.cancel();
    release_tx
        .send(())
        .expect("the readiness run should be released after cancellation");
    let finished = run.wait_completed_result();
    assert_eq!(
        finished.reason().name(),
        "cancelled",
        "the stage-boundary cancellation must remain the primary reason: {finished:?}"
    );
    assert!(
        logs_contain("browser case cancellation requested"),
        "a cancellation request must emit an event"
    );
    assert!(
        logs_contain("browser batch observed cancellation before start"),
        "a stage-boundary cancellation must emit an event"
    );
    assert!(
        logs_contain("phase=\"probe\""),
        "the stage-boundary event must name the probe stage"
    );
    assert!(
        logs_contain("category=\"cancelled\""),
        "cancellation events must carry the bounded cancelled category"
    );
    assert!(
        logs_contain("adapter_id=") && logs_contain("generation="),
        "cancellation events must carry adapter and generation identity"
    );
}

#[tracing_test::traced_test]
#[test]
fn a_supervisor_spawn_failure_emits_a_bounded_error() {
    crate::agent_browser::trace::record_spawn_failure(7);
    assert!(
        logs_contain("cannot start the case supervisor"),
        "a spawn failure must emit an error event"
    );
    assert!(
        logs_contain("category=\"spawn\""),
        "the spawn failure event must carry the bounded spawn category"
    );
    assert!(
        logs_contain("adapter_id=") && logs_contain("generation="),
        "the spawn failure event must carry adapter and generation identity"
    );
}
