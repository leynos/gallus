//! Cancellation and partial-report tests for the adapter.
//!
//! These tests drive `CaseRun` with an injected runner that blocks on a named
//! stage behind a gate, so cancellation and deadline expiry are deterministic:
//! the test releases the gate explicitly and observes prompt return, partial
//! sessions, and cleanup without relying on scheduler timing.

use std::{
    sync::Arc,
    time::{Duration, Instant},
};

use rstest::rstest;
use tempfile::TempDir;

use super::{
    cancel_support::{
        CLOSE,
        Gate,
        GatedRunner,
        READINESS,
        gated_adapter,
        owned_request,
        session_of,
        short_config,
    },
    fake::{FakeRunner, Mode},
    fixture::adapter_with_config,
};
use crate::{
    agent_browser::{
        AgentBrowserAdapter,
        CaseRun,
        Support,
        admission::OpenAdmission,
        fs::SystemDirectoryOps,
        process::{ProcessOutput, ProcessRunner, ProcessSpec},
        trace::SystemClock,
    },
    case::{
        BatchOutcome,
        CancellationToken,
        CaseRequest,
        CaseResult,
        CaseStatus,
        MeasurementFailure,
        MeasurementOutcome,
        SessionEvidence,
        outcome_case,
    },
};

/// A gated readiness seam shared by tests that cancel a blocked wait.
///
/// Keeping the release sender inside the fixture means dropping it opens the
/// gate, so a test cannot accidentally hold the supervisor forever.
struct GatedReadiness {
    root: TempDir,
    inner: Arc<FakeRunner>,
    runner: Arc<dyn ProcessRunner>,
    reached: std::sync::mpsc::Receiver<()>,
    _release: Option<std::sync::mpsc::Sender<()>>,
}

#[rstest::fixture]
fn gated_readiness() -> GatedReadiness {
    let root = TempDir::new().expect("the scratch root should exist");
    let inner = FakeRunner::new(Mode::WellFormed(super::well_formed()));
    let (gate, reached, release) = Gate::new(READINESS);
    let runner: Arc<dyn ProcessRunner> = Arc::new(GatedRunner {
        inner: Arc::clone(&inner),
        gate,
    });
    GatedReadiness {
        root,
        inner,
        runner,
        reached,
        _release: Some(release),
    }
}

#[rstest]
fn cancelling_a_blocked_readiness_wait_returns_promptly_with_session_evidence(
    gated_readiness: GatedReadiness,
) {
    let root = &gated_readiness.root;
    let inner = &gated_readiness.inner;
    let adapter = gated_adapter(
        Arc::clone(&gated_readiness.runner),
        Arc::new(OpenAdmission),
        short_config(root),
    );
    let token = CancellationToken::new();
    let run = CaseRun::start(adapter.clone(), owned_request(), token.clone());
    gated_readiness
        .reached
        .recv_timeout(Duration::from_secs(5))
        .expect("the readiness stage must be reached");
    // Snapshot the partial report while the readiness gate still holds the
    // supervisor: setup has succeeded, so an intermediate publication that
    // treated any zero exit as the aggregate outcome would already claim a
    // completed batch before readiness and probe have finished.
    let in_flight = run
        .cancellation_report()
        .expect("a leased run must expose a partial report");
    assert_eq!(
        in_flight.evidence().map(|evidence| evidence.batch),
        Some(BatchOutcome::Unobserved),
        "an in-flight readiness wait cannot report a completed batch: {in_flight:?}"
    );
    let cancelled_at = Instant::now();
    token.cancel();
    let result = run.wait_until_result(Duration::from_secs(2));
    assert!(
        cancelled_at.elapsed() < Duration::from_secs(1),
        "cancellation must return promptly, took {:?}",
        cancelled_at.elapsed()
    );
    assert_eq!(
        result.status(),
        CaseStatus::Error,
        "a cancelled case is an execution error: {result:?}"
    );
    assert_eq!(
        result.reason().name(),
        "cancelled",
        "the cancellation reason must be reported: {result:?}"
    );
    assert!(
        session_of(&result).is_some_and(|session| session.starts_with("gallus-")),
        "the partial report must carry the real session: {result:?}"
    );
    assert_partial_readiness_report(&result);
    assert_eq!(
        run.wait_completed_result().reason().name(),
        "cancelled",
        "cleanup must not replace the cancellation reason"
    );
    assert_readiness_stopped_without_probe(inner);
    assert!(
        super::fake::is_empty(root.path()),
        "the cancelled case must still remove its scratch directory"
    );
}

fn assert_partial_readiness_report(result: &CaseResult) {
    assert_eq!(
        result.evidence().map(|evidence| evidence.batch),
        Some(crate::case::BatchOutcome::Unobserved),
        "a cancelled readiness wait cannot report a completed batch: {result:?}"
    );
    assert_eq!(
        result.measured(),
        None,
        "an unfinished probe must not invent a measurement: {result:?}"
    );
}

fn assert_readiness_stopped_without_probe(inner: &FakeRunner) {
    let records = inner.records();
    assert_eq!(
        records.len(),
        2,
        "cancellation must stop the readiness stage before the probe and still close: {}",
        records.len()
    );
    assert!(
        records
            .first()
            .is_some_and(|record| record.arguments.iter().any(|argument| argument == "batch")),
        "the first invocation must be the setup batch"
    );
    assert!(
        records
            .get(1)
            .is_some_and(|record| record.arguments.iter().any(|argument| argument == "close")),
        "the last invocation must be the session close"
    );
}

#[test]
fn cancellation_before_a_lease_invents_no_session() {
    let root = TempDir::new().expect("the scratch root should exist");
    let inner = FakeRunner::new(Mode::WellFormed(super::well_formed()));
    let adapter = adapter_with_config(Arc::clone(&inner), short_config(&root));
    let token = CancellationToken::new();
    token.cancel();
    let run = CaseRun::start(adapter, owned_request(), token);
    let result = run.wait_completed_result();
    assert_eq!(
        result.reason().name(),
        "cancelled",
        "a pre-cancelled case must report cancellation: {result:?}"
    );
    assert!(
        result.evidence().is_none(),
        "a case cancelled before its lease must not invent a session: {result:?}"
    );
    assert!(
        run.cancellation_report().is_none(),
        "no partial report exists before a lease"
    );
    assert!(
        inner.records().is_empty(),
        "no browser process may start for a pre-cancelled case"
    );
}

#[rstest]
fn a_cancelled_cleanup_still_terminates_verified_survivors(gated_readiness: GatedReadiness) {
    let table = Arc::new(super::table_tests::FakeProcessTable::new(vec![
        Ok(super::table_tests::FakeProcessTable::owned(vec![42])),
        Ok(super::table_tests::FakeProcessTable::owned(Vec::new())),
    ]));
    let config = short_config(&gated_readiness.root);
    let adapter = AgentBrowserAdapter::with_support(
        config,
        Support {
            runner: Arc::clone(&gated_readiness.runner),
            processes: table.clone(),
            directories: Arc::new(SystemDirectoryOps),
            clock: Arc::new(SystemClock),
            admission: Arc::new(OpenAdmission),
        },
    );
    let token = CancellationToken::new();
    let run = CaseRun::start(adapter, owned_request(), token.clone());
    gated_readiness
        .reached
        .recv_timeout(Duration::from_secs(5))
        .expect("the readiness stage must be reached");
    token.cancel();
    let result = run.wait_completed_result();
    assert_eq!(
        result.reason().name(),
        "cancelled",
        "a verified clean teardown keeps the cancellation reason: {result:?}"
    );
    let terminated = table.terminated();
    assert_eq!(
        terminated
            .iter()
            .map(|(pids, _)| pids.clone())
            .collect::<Vec<_>>(),
        vec![vec![42]],
        "cancellation must still terminate verified-owned survivors"
    );
    assert!(
        super::fake::is_empty(gated_readiness.root.path()),
        "the cancelled case must still remove its scratch directory"
    );
}

#[test]
fn a_failed_readiness_batch_is_published_before_cleanup_finishes() {
    let root = TempDir::new().expect("the scratch root should exist");
    let mut settings = super::well_formed();
    settings.fail_at = Some(3);
    let inner = FakeRunner::new(Mode::WellFormed(settings));
    let (gate, reached, release) = Gate::new(CLOSE);
    let runner: Arc<dyn ProcessRunner> = Arc::new(GatedRunner {
        inner: Arc::clone(&inner),
        gate,
    });
    let adapter = gated_adapter(runner, Arc::new(OpenAdmission), short_config(&root));
    let run = CaseRun::start(adapter, owned_request(), CancellationToken::new());
    reached
        .recv_timeout(Duration::from_secs(5))
        .expect("the close stage must be reached after the readiness failure");
    let pending = run.wait_until_result(Duration::ZERO);
    assert_eq!(
        pending.evidence().map(|evidence| evidence.batch),
        Some(BatchOutcome::Failed),
        "the partial report must carry the failed readiness batch during cleanup: {pending:?}"
    );
    release.send(()).expect("the close gate should release");
    let finished = run.wait_completed_result();
    assert_eq!(
        finished.reason().name(),
        "readiness",
        "the readiness failure must remain primary: {finished:?}"
    );
    assert_eq!(
        finished.evidence().map(|evidence| evidence.batch),
        Some(BatchOutcome::Failed),
        "the final report must keep the failed readiness batch: {finished:?}"
    );
    assert!(
        super::fake::is_empty(root.path()),
        "the failed readiness case must still remove its scratch directory"
    );
}

#[test]
fn a_cancelled_readiness_with_an_observed_nonzero_exit_reports_a_failed_batch() {
    struct CancelledAfterExitRunner {
        inner: Arc<dyn ProcessRunner>,
    }

    impl ProcessRunner for CancelledAfterExitRunner {
        fn run(&self, spec: &ProcessSpec) -> Result<ProcessOutput, MeasurementFailure> {
            if super::support::stage_of(spec) == "readiness" {
                return Err(MeasurementFailure::Cancelled {
                    batch: BatchOutcome::Failed,
                });
            }
            self.inner.run(spec)
        }
    }

    let root = TempDir::new().expect("the scratch root should exist");
    let inner = FakeRunner::new(Mode::WellFormed(super::well_formed()));
    let (gate, reached, release) = Gate::new(CLOSE);
    let gated: Arc<dyn ProcessRunner> = Arc::new(GatedRunner {
        inner: Arc::clone(&inner),
        gate,
    });
    let runner: Arc<dyn ProcessRunner> = Arc::new(CancelledAfterExitRunner { inner: gated });
    let adapter = gated_adapter(runner, Arc::new(OpenAdmission), short_config(&root));
    let run = CaseRun::start(adapter, owned_request(), CancellationToken::new());
    reached
        .recv_timeout(Duration::from_secs(5))
        .expect("the close stage must be reached after the cancelled readiness failure");
    let pending = run.wait_until_result(Duration::ZERO);
    assert_eq!(
        pending.reason().name(),
        "cancelled",
        "a cancelled readiness failure must keep cancellation as its reason: {pending:?}"
    );
    assert_eq!(
        pending.evidence().map(|evidence| evidence.batch),
        Some(BatchOutcome::Failed),
        "an observed non-zero exit must publish a failed batch before cleanup: {pending:?}"
    );
    release.send(()).expect("the close gate should release");
    let finished = run.wait_completed_result();
    assert_eq!(
        finished.evidence().map(|evidence| evidence.batch),
        Some(BatchOutcome::Failed),
        "the final report must keep the failed batch after cleanup: {finished:?}"
    );
    assert!(
        super::fake::is_empty(root.path()),
        "the cancelled readiness case must still remove its scratch directory"
    );
}

#[test]
fn the_partial_report_keeps_request_metadata_and_session() {
    let shared = SessionEvidence {
        session: "gallus-test".to_owned(),
        namespace: "gallus-test".to_owned(),
        generation: 3,
        batch: crate::case::BatchOutcome::Unobserved,
    };
    let contract = super::fake::contract();
    let scenario = super::fake::scenario();
    let viewport = super::fake::viewport();
    let request = CaseRequest {
        contract: &contract,
        scenario: &scenario,
        viewport,
    };
    let outcome = MeasurementOutcome {
        measurement: None,
        failure: Some(MeasurementFailure::Cancelled {
            batch: BatchOutcome::Unobserved,
        }),
        cleanup: None,
        evidence: Some(shared.clone()),
    };
    let result = outcome_case(&request, &outcome);
    assert_eq!(
        result.reason().name(),
        "cancelled",
        "the cancellation must be the primary reason"
    );
    assert_eq!(
        result.status(),
        CaseStatus::Error,
        "cancellation is an error status"
    );
    assert_eq!(
        result.rule_line(),
        contract.rule_line(),
        "the partial report must keep the request's rule line"
    );
    assert_eq!(
        result.scenario().fixture_id,
        scenario.fixture_id(),
        "the partial report must keep the scenario identity"
    );
    assert_eq!(
        result.evidence(),
        Some(&shared),
        "the partial report must retain the complete session evidence"
    );
}
