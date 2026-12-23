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
    let adapter_id = run.adapter_id();
    let generation = run
        .generation()
        .expect("the leased run must publish a generation");
    drop(release);
    logs_assert(|lines: &[&str]| validate_pending_event(lines, adapter_id, generation));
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
    let adapter_id = run.adapter_id();
    let generation = run
        .generation()
        .expect("the leased run must publish a generation");
    logs_assert(|lines: &[&str]| validate_stage_cancellation_events(lines, adapter_id, generation));
}

#[tracing_test::traced_test]
#[test]
fn a_supervisor_spawn_failure_emits_a_bounded_error() {
    crate::agent_browser::trace::record_spawn_failure(7);
    logs_assert(|lines: &[&str]| validate_spawn_failure_event(lines));
}

fn validate_pending_event(lines: &[&str], adapter_id: u64, generation: u64) -> Result<(), String> {
    let line = lines
        .iter()
        .find(|line| line.contains("browser case wait expired while cleanup remained pending"))
        .ok_or_else(|| "a pending wait expiry must emit a warning event".to_owned())?;
    require_fields(
        line,
        &[
            "category=\"cleanup_pending\"".to_owned(),
            "elapsed_ms=".to_owned(),
            format!("adapter_id={adapter_id}"),
            format!("generation={generation}"),
        ],
    )
}

fn validate_stage_cancellation_events(
    lines: &[&str],
    adapter_id: u64,
    generation: u64,
) -> Result<(), String> {
    let identity = [
        format!("adapter_id={adapter_id}"),
        format!("generation={generation}"),
    ];
    let request = lines
        .iter()
        .find(|line| line.contains("browser case cancellation requested"))
        .ok_or_else(|| "a cancellation request must emit an event".to_owned())?;
    require_fields(
        request,
        &[
            "category=\"cancelled\"".to_owned(),
            identity[0].clone(),
            identity[1].clone(),
        ],
    )?;
    let boundary = lines
        .iter()
        .find(|line| line.contains("browser batch observed cancellation before start"))
        .ok_or_else(|| "a stage-boundary cancellation must emit an event".to_owned())?;
    require_fields(
        boundary,
        &[
            "phase=\"probe\"".to_owned(),
            "category=\"cancelled\"".to_owned(),
            identity[0].clone(),
            identity[1].clone(),
        ],
    )
}

fn validate_spawn_failure_event(lines: &[&str]) -> Result<(), String> {
    let line = lines
        .iter()
        .find(|line| line.contains("cannot start the case supervisor"))
        .ok_or_else(|| "a spawn failure must emit an error event".to_owned())?;
    require_fields(
        line,
        &[
            "category=\"spawn\"".to_owned(),
            "adapter_id=7".to_owned(),
            "generation=0".to_owned(),
        ],
    )
}

fn require_fields(line: &str, fields: &[String]) -> Result<(), String> {
    fields.iter().try_for_each(|field| {
        if line.contains(field) {
            Ok(())
        } else {
            Err(format!("event record is missing {field}: {line}"))
        }
    })
}
