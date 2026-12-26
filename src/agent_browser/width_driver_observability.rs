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
    event_expectations::{
        EventExpectation,
        EventIdentity,
        validate_pending_event,
        validate_spawn_failure_event,
        validate_stage_cancellation_events,
    },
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
    let _ = release_tx.send(()).ok();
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

/// Measures a survivor case and asserts its cleanup failure reason.
fn run_survivor_case(
    scans: Vec<Result<crate::agent_browser::OwnershipScan, String>>,
    diagnostic: &str,
) -> ObservedSurvivorScan {
    let table = Arc::new(FakeProcessTable::new(scans));
    let observed = run_survivor_scan(table);
    assert_eq!(
        observed.result.reason().name(),
        "cleanup",
        "{diagnostic}: {:?}",
        observed.result
    );
    observed
}

#[tracing_test::traced_test]
#[test]
fn survivor_warnings_carry_adapter_and_generation() {
    let observed = run_survivor_case(
        vec![
            Ok(FakeProcessTable::owned(vec![42])),
            Ok(FakeProcessTable::owned(vec![42])),
        ],
        "a surviving owned process must fail cleanup",
    );
    logs_assert(|lines: &[&str]| {
        EventExpectation::new("owned processes survived close")
            .with_category("survivor_scan")
            .with_identity(observed.identity)
            .with_survivors(1)
            .validate(lines)
    });
}

#[tracing_test::traced_test]
#[test]
fn survivor_scan_failures_carry_adapter_and_generation() {
    let observed = run_survivor_case(
        vec![Err("proc unavailable".to_owned())],
        "an uninspectable process table must fail cleanup",
    );
    logs_assert(|lines: &[&str]| {
        EventExpectation::new("cannot inspect owned processes")
            .with_category("survivor_scan")
            .with_identity(observed.identity)
            .validate(lines)
    });
}

/// The adapter identity and published generation observed through a case result.
struct ObservedSurvivorScan {
    result: crate::case::CaseResult,
    identity: EventIdentity,
}

/// Measures one case against an injected process table for survivor telemetry.
fn run_survivor_scan(table: Arc<FakeProcessTable>) -> ObservedSurvivorScan {
    let root = TempDir::new().expect("the scratch root should exist");
    let runner = FakeRunner::new(Mode::WellFormed(super::well_formed()));
    let (adapter, _config) = adapter_with_table(&root, runner, table);
    let adapter_id = adapter.id;
    let result = measure(&adapter);
    let generation = result
        .evidence()
        .expect("a measured case must publish its session evidence")
        .generation;
    ObservedSurvivorScan {
        result,
        identity: EventIdentity::new(adapter_id, generation),
    }
}
