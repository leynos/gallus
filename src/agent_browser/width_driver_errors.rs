//! Adapter failure-path tests.
//!
//! These tests use the parent module's synthesising runner and helpers.

use super::*;

#[test]
fn malformed_json_is_a_protocol_error() {
    let result = run_mode(Mode::Raw {
        stdout: b"not json".to_vec(),
        status: Some(0),
        truncated: false,
    });
    assert_eq!(
        result.status(),
        CaseStatus::Error,
        "malformed JSON is an execution error"
    );
}

#[test]
fn an_oversized_response_is_rejected() {
    let result = run_mode(Mode::Raw {
        stdout: vec![b' '; 70 * 1024],
        status: Some(0),
        truncated: true,
    });
    assert_eq!(
        result.status(),
        CaseStatus::Error,
        "a truncated response is not evidence"
    );
}

#[test]
fn a_timeout_is_an_error() {
    let result = run_mode(Mode::Error(MeasurementFailure::Timeout {
        phase: "batch".to_owned(),
    }));
    assert_eq!(
        result.status(),
        CaseStatus::Error,
        "a timeout cannot become a verdict"
    );
    assert_eq!(result.reason().name(), "timeout", "the timeout reason");
}

#[test]
fn a_transport_failure_is_an_error() {
    let result = run_mode(Mode::Error(MeasurementFailure::Transport(
        "cannot start".to_owned(),
    )));
    assert_eq!(
        result.status(),
        CaseStatus::Error,
        "a transport failure is an execution error"
    );
}

#[test]
fn cleanup_failure_quarantines_the_adapter() {
    let root = TempDir::new().expect("the scratch root should exist");
    let runner = FakeRunner::with_close_failure(Mode::WellFormed(well_formed()));
    let adapter = adapter(Arc::clone(&runner), &root);
    let first = measure(&adapter);
    assert_eq!(
        first.status(),
        CaseStatus::Error,
        "a cleanup failure outranks the passing measurement"
    );
    assert!(
        first
            .subordinate()
            .iter()
            .any(|reason| reason.name() == "passed"),
        "the passing measurement must remain subordinate"
    );
    let second = measure(&adapter);
    assert_eq!(
        second.reason().name(),
        "quarantined",
        "a failed cleanup must quarantine the adapter"
    );
    assert_eq!(
        runner.batches(),
        1,
        "a quarantined adapter must not start another batch"
    );
}

#[test]
fn distinct_cases_use_distinct_sessions_and_generations() {
    let root = TempDir::new().expect("the scratch root should exist");
    let runner = FakeRunner::new(Mode::WellFormed(well_formed()));
    let adapter = adapter(Arc::clone(&runner), &root);
    let first = measure(&adapter);
    let second = measure(&adapter);
    let first_evidence = first.evidence().expect("the first session evidence");
    let second_evidence = second.evidence().expect("the second session evidence");
    assert_ne!(
        first_evidence.session, second_evidence.session,
        "each case must own a fresh session"
    );
    assert_eq!(
        second_evidence.generation,
        first_evidence.generation + 1,
        "each lease must carry a new generation"
    );
}

struct BlockingRunner {
    started: Arc<Barrier>,
    release: Arc<Barrier>,
}

impl ProcessRunner for BlockingRunner {
    fn run(&self, spec: &ProcessSpec) -> Result<ProcessOutput, MeasurementFailure> {
        if spec.arguments.iter().any(|argument| argument == "close") {
            return Ok(ProcessOutput {
                status: Some(0),
                stdout: Vec::new(),
                stderr: Vec::new(),
                is_truncated: false,
            });
        }
        self.started.wait();
        self.release.wait();
        Err(MeasurementFailure::Transport("released".to_owned()))
    }
}

#[test]
fn a_busy_adapter_rejects_immediately() {
    let root = TempDir::new().expect("the scratch root should exist");
    let blocking = Arc::new(BlockingRunner {
        started: Arc::new(Barrier::new(2)),
        release: Arc::new(Barrier::new(2)),
    });
    let runner: Arc<dyn ProcessRunner> = Arc::clone(&blocking) as Arc<dyn ProcessRunner>;
    let adapter = AgentBrowserAdapter::with_runner(
        AgentBrowserConfig::new(
            std::path::PathBuf::from("/usr/bin/agent-browser"),
            root.path().to_path_buf(),
        ),
        runner,
    );
    std::thread::scope(|scope| {
        let first = scope.spawn(|| measure(&adapter));
        blocking.started.wait();
        let busy = measure(&adapter);
        assert_eq!(
            busy.reason().name(),
            "busy",
            "an occupied slot must reject immediately"
        );
        blocking.release.wait();
        let first_result = first.join().expect("the first case should finish");
        assert_eq!(
            first_result.status(),
            CaseStatus::Error,
            "the released runner reports a transport failure"
        );
    });
}
