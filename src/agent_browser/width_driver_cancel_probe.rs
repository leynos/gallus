//! Probe-stage cancellation, batch-preparation, and runner start-event coverage.
//!
//! These tests complete the cancellation matrix for the later stages: a
//! blocked probe returns promptly without inventing a measurement, an
//! oversized probe batch fails before it starts, and the runner emits the
//! structured start event that marks a stage as in flight.

use std::{
    sync::Arc,
    time::{Duration, Instant},
};

use tempfile::TempDir;

use super::cancel_support::{
    Gate,
    GatedRunner,
    PROBE,
    gated_adapter,
    measure_on,
    owned_request,
    session_of,
    short_config,
};
use crate::{
    agent_browser::{
        AgentBrowserAdapter,
        CaseRun,
        Support,
        admission::OpenAdmission,
        fs::DirectoryOps,
        process::{
            Deadline,
            ProcessOutput,
            ProcessRunner,
            ProcessSpec,
            StartedEvent,
            SystemRunner,
        },
        trace::SystemClock,
        width_driver::fake::{FakeRunner, Mode, scenario, viewport},
    },
    case::{
        BatchOutcome,
        CancellationToken,
        CaseResult,
        CaseStatus,
        MeasurementFailure,
        OwnedCaseRequest,
    },
    contract::Contract,
};

/// The runner announces a stage's start once the child and its pipes are live,
/// so a caller can distinguish an in-flight readiness wait from a stuck setup.
#[tracing_test::traced_test]
#[test]
fn the_runner_emits_a_start_event_with_its_stage_name() {
    let spec = ProcessSpec {
        program: std::path::PathBuf::from("/bin/sh"),
        arguments: vec![
            std::ffi::OsString::from("-c"),
            std::ffi::OsString::from("true"),
        ],
        environment: vec![(
            std::ffi::OsString::from("PATH"),
            std::ffi::OsString::from("/usr/bin:/bin"),
        )],
        working_directory: None,
        stdin: Vec::new(),
        deadline: Deadline::after(Duration::from_secs(2)),
        cancellation: None,
        started_event: Some(StartedEvent {
            adapter_id: 0,
            generation: 1,
            stage: "readiness",
        }),
    };
    let output = SystemRunner::default()
        .run(&spec)
        .expect("the short shell command should succeed");
    assert_eq!(
        output.status,
        Some(0),
        "the start event probe must complete cleanly"
    );
    assert!(
        logs_contain("browser batch started") && logs_contain("phase=\"readiness\""),
        "the readiness stage start must be observable in the tracing output"
    );
}

/// Cancellation while the read-only probe batch is blocked stops before any
/// measurement is published and still closes and removes the scratch root.
#[test]
fn cancelling_a_blocked_probe_returns_promptly_without_a_measurement() {
    let root = TempDir::new().expect("the scratch root should exist");
    let inner = FakeRunner::new(Mode::WellFormed(super::well_formed()));
    let (gate, reached, _release) = Gate::new(PROBE);
    let runner: Arc<dyn ProcessRunner> = Arc::new(GatedRunner {
        inner: Arc::clone(&inner),
        gate,
    });
    let adapter = gated_adapter(runner, Arc::new(OpenAdmission), short_config(&root));
    let token = CancellationToken::new();
    let run = CaseRun::start(adapter, owned_request(), token.clone());
    reached
        .recv_timeout(Duration::from_secs(5))
        .expect("the probe stage must be reached");
    let in_flight = run
        .cancellation_report()
        .expect("a leased run must expose a partial report");
    assert_eq!(
        in_flight.evidence().map(|evidence| evidence.batch),
        Some(BatchOutcome::Unobserved),
        "an in-flight probe cannot report a completed batch: {in_flight:?}"
    );
    let cancelled_at = Instant::now();
    token.cancel();
    let partial = run.wait_until_result(Duration::from_secs(2));
    assert!(
        cancelled_at.elapsed() < Duration::from_secs(1),
        "probe cancellation must return promptly, took {:?}",
        cancelled_at.elapsed()
    );
    assert_eq!(
        partial.reason().name(),
        "cancelled",
        "the probe cancellation must be the primary reason: {partial:?}"
    );
    assert!(
        session_of(&partial).is_some_and(|session| session.starts_with("gallus-")),
        "the partial report must retain the lease session: {partial:?}"
    );
    assert_eq!(
        partial.evidence().map(|evidence| evidence.batch),
        Some(BatchOutcome::Unobserved),
        "a cancelled probe cannot report a completed batch: {partial:?}"
    );
    assert_eq!(
        partial.measured(),
        None,
        "a cancelled probe must not invent a measurement: {partial:?}"
    );
    let finished = run.wait_completed_result();
    assert_eq!(
        finished.reason().name(),
        "cancelled",
        "verified cleanup must keep the cancellation reason: {finished:?}"
    );
    let records = inner.records();
    assert_eq!(
        records.len(),
        3,
        "setup, readiness, and close may run, but no probe: {}",
        records.len()
    );
    assert!(
        super::fake::is_empty(root.path()),
        "the cancelled probe must still remove its scratch directory"
    );
}

/// A runner that panics, proving a supervisor panic still publishes a terminal
/// outcome so a draining `close` cannot wait forever.
struct PanickingRunner;

fn panic_now() -> ! {
    panic!("the injected runner panicked");
}

impl ProcessRunner for PanickingRunner {
    fn run(&self, spec: &ProcessSpec) -> Result<ProcessOutput, MeasurementFailure> {
        if super::support::stage_of(spec) == "close" {
            return Ok(ProcessOutput {
                status: Some(0),
                stdout: Vec::new(),
                is_truncated: false,
            });
        }
        panic_now()
    }
}

#[test]
fn a_supervisor_panic_publishes_a_transport_failure() {
    let root = TempDir::new().expect("the scratch root should exist");
    let adapter = gated_adapter(
        Arc::new(PanickingRunner),
        Arc::new(OpenAdmission),
        short_config(&root),
    );
    let run = CaseRun::start(adapter, owned_request(), CancellationToken::new());
    let result = run.wait_completed_result();
    assert_eq!(
        result.reason().name(),
        "transport",
        "a supervisor panic must surface as a transport failure: {result:?}"
    );
    assert!(
        result
            .reason()
            .detail()
            .is_some_and(|detail| detail.contains("execution panicked")
                && !detail.contains("the injected runner panicked")),
        "the panic failure must be categorized without exposing the payload: {result:?}"
    );
    assert!(
        run.is_finished(),
        "a panicked case must still publish a terminal outcome"
    );
    assert!(
        super::fake::is_empty(root.path()),
        "cleanup must still remove the scratch root after a measurement panic"
    );
}

/// A directory seam whose removal panics, so cleanup itself panics while the
/// measurement completes normally.
struct PanickingDirectories;

impl DirectoryOps for PanickingDirectories {
    fn remove(&self, _root: &std::path::Path, _name: &str) -> Result<(), String> {
        panic_during_cleanup()
    }
}

fn panic_during_cleanup() -> ! {
    panic!("the injected directory removal panicked");
}

#[test]
fn a_cleanup_panic_quarantines_the_slot_and_is_reported_as_cleanup() {
    let root = TempDir::new().expect("the scratch root should exist");
    let inner = FakeRunner::new(Mode::WellFormed(super::well_formed()));
    let adapter = AgentBrowserAdapter::with_support(
        short_config(&root),
        Support {
            runner: inner,
            processes: Arc::new(super::table_tests::FakeProcessTable::new(Vec::new())),
            directories: Arc::new(PanickingDirectories),
            clock: Arc::new(SystemClock),
            admission: Arc::new(OpenAdmission),
        },
    );
    let first = measure_on(&adapter);
    assert_eq!(
        first.reason().name(),
        "cleanup",
        "a cleanup panic must be reported as a cleanup failure: {first:?}"
    );
    assert!(
        first
            .reason()
            .detail()
            .is_some_and(|detail| detail.contains("cleanup panicked")
                && !detail.contains("directory removal panicked")),
        "the cleanup panic must be categorized without exposing its payload: {first:?}"
    );
    let second = measure_on(&adapter);
    assert_eq!(
        second.reason().name(),
        "quarantined",
        "a cleanup panic must quarantine the slot: {second:?}"
    );
    assert!(
        second
            .reason()
            .detail()
            .is_some_and(|detail| detail.contains("cleanup panicked")
                && !detail.contains("directory removal panicked")),
        "the quarantine reason must name the cleanup panic, not a poisoned lock: {second:?}"
    );
}

const OVERSIZED_SELECTOR_CHARS: usize = 14_000;

/// Builds a request whose accepted contract selector is long enough that the
/// repeated probe commands exceed the batch byte cap.
fn request_with_oversized_probe_selector() -> OwnedCaseRequest {
    let selector = format!("#{}", "a".repeat(OVERSIZED_SELECTOR_CHARS));
    let source = format!(
        "@objects\n    checkout css {selector}\n\n= Checkout =\n    checkout:\n        width 240 \
         to 720 px\n"
    );
    let contract = Contract::from_galen(&source, "galen-core-v1")
        .expect("the long-selector contract should be accepted");
    OwnedCaseRequest::new(contract, scenario(), viewport())
}

/// Asserts that an oversized probe failure kept the evidence unobserved.
fn assert_oversized_probe_outcome(finished: &CaseResult, cancelled: &CaseResult) {
    assert_eq!(
        finished.status(),
        CaseStatus::Error,
        "an oversized probe batch is an execution error: {finished:?}"
    );
    assert_eq!(
        finished.reason().name(),
        "protocol",
        "the byte-cap failure must be reported as protocol: {finished:?}"
    );
    assert!(
        finished
            .reason()
            .detail()
            .is_some_and(|detail| detail.contains("exceeds its byte cap")),
        "the protocol failure must retain the byte-cap detail: {finished:?}"
    );
    assert_eq!(
        finished.measured(),
        None,
        "a probe that did not start must not produce a measurement: {finished:?}"
    );
    for (label, report) in [("final", finished), ("cancellation", cancelled)] {
        assert_eq!(
            report.evidence().map(|evidence| evidence.batch),
            Some(BatchOutcome::Unobserved),
            "the {label} evidence must remain unobserved: {report:?}"
        );
        assert_eq!(
            report.reason().name(),
            "protocol",
            "the {label} report must retain the protocol failure: {report:?}"
        );
    }
}

/// Asserts that only setup and readiness batches started.
fn assert_only_setup_and_readiness_started(records: &[super::fake::Recorded]) {
    assert_eq!(
        records.len(),
        3,
        "setup, readiness, and close may run, but the probe must not start: {records:?}"
    );
    let batches: Vec<_> = records
        .iter()
        .filter(|record| !record.arguments.iter().any(|argument| argument == "close"))
        .map(super::support::commands)
        .collect();
    assert_eq!(
        batches.len(),
        2,
        "only the setup and readiness batches may start: {batches:?}"
    );
    for (index, expected) in ["open", "wait"].into_iter().enumerate() {
        assert_eq!(
            batches
                .get(index)
                .and_then(|commands| commands.first())
                .and_then(|command| command.first())
                .map(String::as_str),
            Some(expected),
            "batch {index} must be {expected}: {batches:?}"
        );
    }
}

/// A probe batch that exceeds the byte cap fails before the probe launches and
/// leaves both final and cancellation evidence unobserved.
#[test]
fn an_oversized_probe_batch_does_not_start_or_complete() {
    let root = TempDir::new().expect("the scratch root should exist");
    let inner = FakeRunner::new(Mode::WellFormed(super::well_formed()));
    let runner: Arc<dyn ProcessRunner> = Arc::clone(&inner) as Arc<dyn ProcessRunner>;
    let adapter = gated_adapter(runner, Arc::new(OpenAdmission), short_config(&root));
    let run = CaseRun::start(
        adapter,
        request_with_oversized_probe_selector(),
        CancellationToken::new(),
    );
    let finished = run.wait_completed_result();
    let cancelled = run
        .cancellation_report()
        .expect("a leased run must expose its latest evidence");
    assert_oversized_probe_outcome(&finished, &cancelled);
    assert_only_setup_and_readiness_started(&inner.records());
    assert!(
        super::fake::is_empty(root.path()),
        "the failed case must still remove its scratch directory"
    );
}
