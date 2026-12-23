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
    fixture::measure,
    table_tests::{FakeProcessTable, adapter_with_table},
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

/// Matches a field with its complete value, allowing bounded separators around
/// it. Fields ending in `=` require a complete non-empty numeric value.
fn field_matches(line: &str, field: &str) -> bool {
    if !field.ends_with('=') {
        return contains_bounded(line, field);
    }
    line.match_indices(field).any(|(index, _)| {
        let before_ok = boundary_before(line, index);
        let after_prefix = line.get(index + field.len()..).unwrap_or("");
        let without_digits =
            after_prefix.trim_start_matches(|character: char| character.is_ascii_digit());
        let has_digits = without_digits.len() < after_prefix.len();
        let after_ok = without_digits.chars().next().is_none_or(is_field_boundary);
        before_ok && has_digits && after_ok
    })
}

fn contains_bounded(line: &str, field: &str) -> bool {
    line.match_indices(field).any(|(index, _)| {
        let before_ok = boundary_before(line, index);
        let after_ok = line
            .get(index + field.len()..)
            .and_then(|rest| rest.chars().next())
            .is_none_or(is_field_boundary);
        before_ok && after_ok
    })
}

fn boundary_before(line: &str, index: usize) -> bool {
    line.get(..index)
        .and_then(|prefix| prefix.chars().next_back())
        .is_none_or(is_field_boundary)
}

fn is_field_boundary(character: char) -> bool {
    character.is_whitespace() || matches!(character, '{' | '}' | ':' | ',')
}

#[cfg(test)]
mod field_tests {
    //! Boundary tests for complete event-field value matching.

    use super::field_matches;

    #[test]
    fn numeric_fields_require_the_complete_value() {
        assert!(
            field_matches("adapter_id=7 generation=1", "adapter_id=7"),
            "an exact adapter field must match"
        );
        assert!(
            field_matches("adapter_id=7 generation=1", "generation=1"),
            "an exact generation field must match"
        );
        assert!(
            !field_matches("adapter_id=70 generation=1", "adapter_id=7"),
            "a longer adapter identifier must not match its numeric prefix"
        );
        assert!(
            !field_matches("adapter_id=7 generation=10", "generation=1"),
            "a longer generation must not match its numeric prefix"
        );
    }

    #[test]
    fn prefixed_elapsed_fields_require_digits_and_boundaries() {
        assert!(
            field_matches("elapsed_ms=12 category=\"cleanup_pending\"", "elapsed_ms="),
            "a numeric elapsed field must match"
        );
        assert!(
            !field_matches("elapsed_ms= category=\"cleanup_pending\"", "elapsed_ms="),
            "an empty elapsed field must not match"
        );
        assert!(
            !field_matches("other_elapsed_ms=12", "elapsed_ms="),
            "a longer field name must not match its elapsed prefix"
        );
        assert!(
            !field_matches("elapsed_ms=12ms", "elapsed_ms="),
            "a non-numeric suffix must not count as a complete numeric value"
        );
    }
}
