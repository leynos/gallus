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
    event_fields::field_matches,
    fake::{FakeRunner, Mode},
    fixture::measure,
    table_tests::{FakeProcessTable, adapter_with_table},
};
use crate::{
    agent_browser::{
        CaseRun,
        admission::OpenAdmission,
        process::{ProcessOutput, ProcessRunner, ProcessSpec},
        render_case_result,
    },
    case::{CancellationToken, CaseStatus, MeasurementFailure},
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
    let elapsed = Duration::from_millis(4321);
    let wait = run.expire_wait(elapsed);
    assert_eq!(
        wait.expired_after(),
        Some(elapsed),
        "a pending expiry observation must carry the caller wait interval"
    );
    let pending = render_case_result(&run, &wait.into_outcome());
    assert_eq!(
        pending.reason().name(),
        "cleanup",
        "a pending deadline report must carry the cleanup-pending reason: {pending:?}"
    );
    run.observer().pending_expiry(elapsed);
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
    logs_assert(|lines: &[&str]| validate_pending_event(lines, adapter_id, generation, 4321));
}

#[tracing_test::traced_test]
#[test]
fn a_wait_or_expiry_call_does_not_emit_pending_telemetry() {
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
    let waited = run.wait_until(Duration::ZERO);
    assert!(
        waited.expired_after().is_some(),
        "a zero caller budget must report its expiry interval: {waited:?}"
    );
    let expired = run.expire_wait(Duration::from_millis(99));
    assert_eq!(
        expired.expired_after(),
        Some(Duration::from_millis(99)),
        "a pending polling expiry must report its interval"
    );
    run.cancel();
    let finished = run.wait_completed_result();
    assert_eq!(
        finished.reason().name(),
        "cancelled",
        "the supervisor must still finish with the cancellation reason: {finished:?}"
    );
    drop(release);
    logs_assert(|lines: &[&str]| {
        if lines
            .iter()
            .any(|line| line.contains("browser case wait expired while cleanup remained pending"))
        {
            Err("wait and expiry observations must not emit pending telemetry".to_owned())
        } else {
            Ok(())
        }
    });
}

#[tracing_test::traced_test]
#[test]
fn an_expiry_after_completion_returns_the_final_result_without_a_pending_event() {
    let root = TempDir::new().expect("the scratch root should exist");
    let inner = FakeRunner::new(Mode::WellFormed(super::well_formed()));
    let adapter = gated_adapter(inner, Arc::new(OpenAdmission), short_config(&root));
    let run = CaseRun::start(adapter, owned_request(), CancellationToken::new());
    let finished = run.wait_completed_result();
    assert_eq!(
        finished.status(),
        CaseStatus::Passed,
        "the completed case must pass before expiry is queried: {finished:?}"
    );
    let expired = render_case_result(
        &run,
        &run.expire_wait(Duration::from_millis(1234)).into_outcome(),
    );
    assert_eq!(
        expired.status(),
        CaseStatus::Passed,
        "an expiry raced after completion must return the final result: {expired:?}"
    );
    assert_eq!(
        expired.measured(),
        Some(720),
        "the final completed measurement must be preserved: {expired:?}"
    );
    logs_assert(|lines: &[&str]| {
        if lines
            .iter()
            .any(|line| line.contains("browser case wait expired while cleanup remained pending"))
        {
            Err("a completed case must not emit a pending expiry event".to_owned())
        } else {
            Ok(())
        }
    });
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
    run.observer().cancellation_requested();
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

#[tracing_test::traced_test]
#[test]
fn survivor_warnings_carry_adapter_and_generation() {
    let root = TempDir::new().expect("the scratch root should exist");
    let runner = FakeRunner::new(Mode::WellFormed(super::well_formed()));
    let table = Arc::new(FakeProcessTable::new(vec![
        Ok(FakeProcessTable::owned(vec![42])),
        Ok(FakeProcessTable::owned(vec![42])),
    ]));
    let (adapter, _config) = adapter_with_table(&root, runner, table);
    let adapter_id = adapter.id;
    let result = measure(&adapter);
    let generation = result
        .evidence()
        .expect("a measured case must publish its session evidence")
        .generation;
    assert_eq!(
        result.reason().name(),
        "cleanup",
        "a surviving owned process must fail cleanup: {result:?}"
    );
    logs_assert(|lines: &[&str]| {
        validate_event_fields(
            lines,
            "owned processes survived close",
            &[
                "category=\"survivor_scan\"".to_owned(),
                "survivors=1".to_owned(),
                format!("adapter_id={adapter_id}"),
                format!("generation={generation}"),
            ],
        )
    });
}

#[tracing_test::traced_test]
#[test]
fn survivor_scan_failures_carry_adapter_and_generation() {
    let root = TempDir::new().expect("the scratch root should exist");
    let runner = FakeRunner::new(Mode::WellFormed(super::well_formed()));
    let table = Arc::new(FakeProcessTable::new(vec![Err(
        "proc unavailable".to_owned()
    )]));
    let (adapter, _config) = adapter_with_table(&root, runner, table);
    let adapter_id = adapter.id;
    let result = measure(&adapter);
    let generation = result
        .evidence()
        .expect("a measured case must publish its session evidence")
        .generation;
    assert_eq!(
        result.reason().name(),
        "cleanup",
        "an uninspectable process table must fail cleanup: {result:?}"
    );
    logs_assert(|lines: &[&str]| {
        validate_event_fields(
            lines,
            "cannot inspect owned processes",
            &[
                "category=\"survivor_scan\"".to_owned(),
                format!("adapter_id={adapter_id}"),
                format!("generation={generation}"),
            ],
        )
    });
}

fn validate_pending_event(
    lines: &[&str],
    adapter_id: u64,
    generation: u64,
    expected_elapsed_ms: u64,
) -> Result<(), String> {
    let line = lines
        .iter()
        .find(|line| line.contains("browser case wait expired while cleanup remained pending"))
        .ok_or_else(|| "a pending wait expiry must emit a warning event".to_owned())?;
    require_fields(
        line,
        &[
            "category=\"cleanup_pending\"".to_owned(),
            format!("elapsed_ms={expected_elapsed_ms}"),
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

fn validate_event_fields(lines: &[&str], message: &str, fields: &[String]) -> Result<(), String> {
    let line = lines
        .iter()
        .find(|line| line.contains(message))
        .ok_or_else(|| format!("an event containing {message:?} must be emitted"))?;
    require_fields(line, fields)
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
        if field_matches(line, field) {
            Ok(())
        } else {
            Err(format!("event record is missing {field}: {line}"))
        }
    })
}
