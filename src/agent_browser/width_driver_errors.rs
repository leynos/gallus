//! Adapter failure-path tests.
//!
//! These tests use the parent module's synthesising runner and helpers.

use std::sync::{Arc, Mutex, mpsc};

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
    started: mpsc::Sender<()>,
    release: Mutex<mpsc::Receiver<()>>,
}

impl ProcessRunner for BlockingRunner {
    fn run(&self, spec: &ProcessSpec) -> Result<ProcessOutput, MeasurementFailure> {
        if spec
            .arguments
            .iter()
            .any(|argument| argument == std::ffi::OsStr::new("close"))
        {
            return Ok(ProcessOutput {
                status: Some(0),
                stdout: Vec::new(),
                is_truncated: false,
            });
        }
        if self.started.send(()).is_err() {
            // The test stopped listening; its deadline reports the failure.
        }
        let released = self
            .release
            .lock()
            .map_err(|_| MeasurementFailure::Transport("release lock poisoned".to_owned()))?
            .recv_timeout(std::time::Duration::from_secs(10))
            .is_ok();
        if released {
            Err(MeasurementFailure::Transport("released".to_owned()))
        } else {
            Err(MeasurementFailure::Transport(
                "release timed out".to_owned(),
            ))
        }
    }
}

#[test]
fn a_busy_adapter_rejects_immediately() {
    let root = TempDir::new().expect("the scratch root should exist");
    let (started, started_events) = mpsc::channel();
    let (release, release_events) = mpsc::channel();
    let blocking = Arc::new(BlockingRunner {
        started,
        release: Mutex::new(release_events),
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
        started_events
            .recv_timeout(std::time::Duration::from_secs(10))
            .expect("the first case should reach the runner");
        let (busy_sender, busy_events) = mpsc::channel();
        let contender_adapter = &adapter;
        let contender = scope.spawn(move || {
            let reason = measure(contender_adapter).reason().name().to_owned();
            if busy_sender.send(reason).is_err() {
                // The test stopped listening; its deadline reports the failure.
            }
        });
        // Bound the contender's own handshake so a blocked slot cannot hang
        // the test. The first worker is released before any assertion runs.
        let busy_reason = busy_events.recv_timeout(std::time::Duration::from_secs(10));
        release.send(()).expect("the release should be delivered");
        let first_result = first.join().expect("the first case should finish");
        contender.join().expect("the contender should finish");
        assert_eq!(
            busy_reason.expect("the contender should report within its deadline"),
            "busy",
            "an occupied slot must reject immediately"
        );
        assert_eq!(
            first_result.status(),
            CaseStatus::Error,
            "the released runner reports a transport failure"
        );
    });
}

#[test]
fn a_missing_count_is_not_absence() {
    let mut settings = well_formed();
    settings.count = 0;
    settings.omit_count = true;
    settings.fail_at = Some(6);
    let result = run(settings);
    assert_eq!(
        result.status(),
        CaseStatus::Error,
        "an omitted count is a protocol failure, not an absent object"
    );
}

#[test]
fn an_unrelated_probe_failure_is_not_absence() {
    let mut settings = well_formed();
    settings.count = 0;
    settings.fail_at = Some(10);
    let result = run(settings);
    assert_eq!(
        result.status(),
        CaseStatus::Error,
        "a failed viewport probe must not be converted into absence"
    );
}

#[test]
fn a_client_dimension_change_is_unstable() {
    let mut settings = well_formed();
    settings.viewport_after = Some(vec![1280, 800, 1, 0, 0, 1279, 800]);
    let result = run(settings);
    assert_eq!(
        result.reason().name(),
        "unstable",
        "a changing client width must invalidate the epoch"
    );
}
