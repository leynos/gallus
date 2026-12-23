//! Cancellation, partial-report, and deadline-ownership tests for the adapter.
//!
//! These tests drive `CaseRun` with an injected runner that blocks on a named
//! stage behind a gate, so cancellation and deadline expiry are deterministic:
//! the test releases the gate explicitly and observes admission, quarantine,
//! and cleanup transitions without relying on scheduler timing.

use std::{
    path::Path,
    sync::{Arc, Mutex, mpsc},
    time::{Duration, Instant},
};

use tempfile::TempDir;

use super::{
    fake::{FakeRunner, Mode},
    fixture::adapter_with_config,
};
use crate::{
    agent_browser::{
        AgentBrowserAdapter,
        AgentBrowserConfig,
        CaseRun,
        Support,
        admission::{Admission, OpenAdmission},
        fs::{DirectoryOps, SystemDirectoryOps},
        process::{ProcessOutput, ProcessRunner, ProcessSpec},
        trace::SystemClock,
    },
    case::{
        CancellationToken,
        CaseRequest,
        CaseResult,
        CaseStatus,
        MeasurementFailure,
        MeasurementOutcome,
        OwnedCaseRequest,
        SessionEvidence,
        outcome_case,
    },
};

const READINESS: &str = "readiness";
pub(super) const CLOSE: &str = "close";

/// A gate that blocks one named stage until the test releases it.
pub(super) struct Gate {
    stage: &'static str,
    reached: mpsc::Sender<()>,
    release: Mutex<mpsc::Receiver<()>>,
}

impl Gate {
    pub(super) fn new(stage: &'static str) -> (Arc<Self>, mpsc::Receiver<()>, mpsc::Sender<()>) {
        let (reached_tx, reached_rx) = mpsc::channel();
        let (release_tx, release_rx) = mpsc::channel();
        (
            Arc::new(Self {
                stage,
                reached: reached_tx,
                release: Mutex::new(release_rx),
            }),
            reached_rx,
            release_tx,
        )
    }
}

/// A runner that delegates to a `FakeRunner` but blocks a named stage.
pub(super) struct GatedRunner {
    pub(super) inner: Arc<FakeRunner>,
    pub(super) gate: Arc<Gate>,
}

impl ProcessRunner for GatedRunner {
    fn run(&self, spec: &ProcessSpec) -> Result<ProcessOutput, MeasurementFailure> {
        if super::support::stage_of(spec) == self.gate.stage {
            let _ = self.gate.reached.send(()).ok();
            let receiver = self
                .gate
                .release
                .lock()
                .map_err(|_| MeasurementFailure::Transport("gate lock poisoned".to_owned()))?;
            wait_for_release(spec, &receiver)?;
        }
        self.inner.run(spec)
    }
}

fn wait_for_release(
    spec: &ProcessSpec,
    receiver: &mpsc::Receiver<()>,
) -> Result<(), MeasurementFailure> {
    loop {
        if spec
            .cancellation
            .as_ref()
            .is_some_and(CancellationToken::is_cancelled)
        {
            return Err(MeasurementFailure::Cancelled);
        }
        match receiver.recv_timeout(Duration::from_millis(10)) {
            Ok(()) | Err(mpsc::RecvTimeoutError::Disconnected) => return Ok(()),
            Err(mpsc::RecvTimeoutError::Timeout) => {}
        }
    }
}

/// A directory seam that blocks removals until the test releases the gate.
pub(super) struct GatedDirectories {
    pub(super) reached: mpsc::Sender<()>,
    pub(super) release: Mutex<mpsc::Receiver<()>>,
    pub(super) released: std::sync::atomic::AtomicBool,
}

impl GatedDirectories {
    fn wait_once(&self) {
        let is_first = !self
            .released
            .swap(true, std::sync::atomic::Ordering::AcqRel);
        if !is_first {
            return;
        }
        if let Ok(receiver) = self.release.lock() {
            let _ = receiver.recv().ok();
        }
    }
}

impl DirectoryOps for GatedDirectories {
    fn remove(&self, root: &Path, name: &str) -> Result<(), String> {
        let _ = self.reached.send(()).ok();
        self.wait_once();
        SystemDirectoryOps.remove(root, name)
    }
}

pub(super) fn owned_request() -> OwnedCaseRequest {
    let contract = crate::agent_browser::width_driver::fake::contract();
    let scenario = crate::agent_browser::width_driver::fake::scenario();
    let viewport = crate::agent_browser::width_driver::fake::viewport();
    OwnedCaseRequest::new(contract, scenario, viewport)
}

pub(super) fn gated_adapter(
    runner: Arc<dyn ProcessRunner>,
    admission: Arc<dyn Admission>,
    config: AgentBrowserConfig,
) -> AgentBrowserAdapter {
    AgentBrowserAdapter::with_support(
        config,
        Support {
            runner,
            processes: Arc::new(super::table_tests::FakeProcessTable::new(Vec::new())),
            directories: Arc::new(SystemDirectoryOps),
            clock: Arc::new(SystemClock),
            admission,
        },
    )
}

pub(super) fn short_config(root: &TempDir) -> AgentBrowserConfig {
    let mut config = AgentBrowserConfig::new(
        std::path::PathBuf::from("/usr/bin/agent-browser"),
        root.path().to_path_buf(),
    );
    config.case_budget = Duration::from_millis(400);
    config.cleanup_budget = Duration::from_millis(150);
    config.readiness_budget = Duration::from_secs(1);
    config
}

pub(super) fn session_of(result: &CaseResult) -> Option<String> {
    result.evidence().map(|evidence| evidence.session.clone())
}

pub(super) fn scenario_request() -> (
    crate::contract::Contract,
    crate::case::Scenario,
    crate::case::Dpr,
) {
    let contract = super::fake::contract();
    let scenario = super::fake::scenario();
    let dpr = crate::case::Dpr::new(1.0).expect("1.0 is admitted");
    (contract, scenario, dpr)
}

#[test]
fn cancelling_a_blocked_readiness_wait_returns_promptly_with_session_evidence() {
    let root = TempDir::new().expect("the scratch root should exist");
    let inner = FakeRunner::new(Mode::WellFormed(super::well_formed()));
    let (gate, reached, _release) = Gate::new(READINESS);
    let runner: Arc<dyn ProcessRunner> = Arc::new(GatedRunner {
        inner: Arc::clone(&inner),
        gate,
    });
    let adapter = gated_adapter(runner, Arc::new(OpenAdmission), short_config(&root));
    let token = CancellationToken::new();
    let run = CaseRun::start(adapter.clone(), owned_request(), token.clone());
    reached
        .recv_timeout(Duration::from_secs(5))
        .expect("the readiness stage must be reached");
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
    assert_eq!(
        result.measured(),
        None,
        "an unfinished probe must not invent a measurement: {result:?}"
    );
    let final_result = run.wait_completed_result();
    assert_eq!(
        final_result.reason().name(),
        "cancelled",
        "cleanup must not replace the cancellation reason: {final_result:?}"
    );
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
    assert!(
        super::fake::is_empty(root.path()),
        "the cancelled case must still remove its scratch directory"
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

#[test]
fn a_cancelled_cleanup_still_terminates_verified_survivors() {
    let root = TempDir::new().expect("the scratch root should exist");
    let inner = FakeRunner::new(Mode::WellFormed(super::well_formed()));
    let (gate, reached, _release) = Gate::new(READINESS);
    let runner: Arc<dyn ProcessRunner> = Arc::new(GatedRunner {
        inner: Arc::clone(&inner),
        gate,
    });
    let table = Arc::new(super::table_tests::FakeProcessTable::new(vec![
        Ok(super::table_tests::FakeProcessTable::owned(vec![42])),
        Ok(super::table_tests::FakeProcessTable::owned(Vec::new())),
    ]));
    let config = short_config(&root);
    let adapter = AgentBrowserAdapter::with_support(
        config,
        Support {
            runner,
            processes: table.clone(),
            directories: Arc::new(SystemDirectoryOps),
            clock: Arc::new(SystemClock),
            admission: Arc::new(OpenAdmission),
        },
    );
    let token = CancellationToken::new();
    let run = CaseRun::start(adapter, owned_request(), token.clone());
    reached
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
        failure: Some(MeasurementFailure::Cancelled),
        cleanup: None,
        evidence: Some(shared),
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
    assert!(
        result.evidence().is_some(),
        "the partial report must keep the session evidence"
    );
}

/// Measures an adapter through the ordinary port without a `CaseRun` handle.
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
        deadline: Duration::from_secs(2),
        cancellation: None,
        started_event: Some(crate::agent_browser::process::StartedEvent {
            adapter_id: 0,
            generation: 1,
            stage: READINESS,
        }),
    };
    let output = crate::agent_browser::process::SystemRunner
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

pub(super) fn measure_on(adapter: &AgentBrowserAdapter) -> CaseResult {
    let (contract, scenario, dpr) = scenario_request();
    let viewport = crate::case::Viewport::new(1280, 800, dpr).expect("the viewport is admitted");
    let request = CaseRequest {
        contract: &contract,
        scenario: &scenario,
        viewport,
    };
    crate::case::check(adapter, &request)
}
