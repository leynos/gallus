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
    // The admission gate is opened so the contender reaches the adapter's own
    // slot lock; the process-wide gate would otherwise reject it first and the
    // slot rejection would never be exercised.
    let adapter = AgentBrowserAdapter::with_runner_and_processes(
        AgentBrowserConfig::new(
            std::path::PathBuf::from("/usr/bin/agent-browser"),
            root.path().to_path_buf(),
        ),
        runner,
        super::super::Support {
            processes: Arc::new(super::super::ownership::SystemProcessTable),
            directories: Arc::new(super::super::fs::SystemDirectoryOps),
            clock: Arc::new(super::super::trace::SystemClock),
            admission: Arc::new(super::super::admission::OpenAdmission)
                as Arc<dyn super::super::admission::Admission>,
        },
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

#[test]
fn a_transformed_object_is_inconclusive() {
    let mut settings = well_formed();
    settings.transform = Some("matrix(1, 0, 0, 1, 0, 0)".to_owned());
    let result = run(settings);
    assert_eq!(
        result.status(),
        CaseStatus::Inconclusive,
        "a transformed object is outside the profile"
    );
    assert_eq!(
        result.reason().name(),
        "capability",
        "the transform must be a capability failure"
    );
}

#[test]
fn a_fractional_width_retains_its_raw_evidence() {
    let mut settings = well_formed();
    settings.fractional_width = Some("720.5".to_owned());
    let result = run(settings);
    assert_eq!(
        result.status(),
        CaseStatus::Inconclusive,
        "a fractional width is outside the integer profile"
    );
    assert_eq!(
        result.raw_width(),
        Some(720.5),
        "the public result must retain the raw fractional width"
    );
}

/// Runs a case whose width field is replaced by `token` and asserts the
/// response is a protocol error with no raw width evidence, not a fractional
/// width. Shared by the malformed-rectangle regressions.
fn assert_malformed_width_is_protocol(token: &str) {
    let mut settings = well_formed();
    settings.fractional_width = Some(token.to_owned());
    let result = run(settings);
    assert_eq!(
        result.status(),
        CaseStatus::Error,
        "a malformed width {token} must be a protocol error"
    );
    assert_eq!(
        result.reason().name(),
        "protocol",
        "a malformed width {token} must not become a fractional-width result"
    );
    assert_eq!(
        result.raw_width(),
        None,
        "a malformed width {token} carries no raw width evidence"
    );
}

#[test]
fn a_non_numeric_width_is_a_protocol_error_not_fractional() {
    // A JSON string is present but not a number: malformed, not fractional.
    assert_malformed_width_is_protocol("\"not-a-number\"");
}

#[test]
fn a_missing_width_field_is_a_protocol_error() {
    // A JSON null is a present-but-absent field: malformed, not fractional, and
    // not absence of the whole object.
    assert_malformed_width_is_protocol("null");
}

#[test]
fn a_backend_error_containing_a_secret_is_not_echoed() {
    let mut settings = well_formed();
    settings.fail_at = Some(2);
    settings.error_text = Some(
        "net::ERR failed for http://user:hunter2@example.test/control.html?token=secret".to_owned(),
    );
    let result = run(settings);
    let detail = result.reason().detail().unwrap_or_default();
    for secret in ["hunter2", "token=secret", "http://"] {
        assert!(
            !detail.contains(secret),
            "the result must not echo {secret:?}: {detail}"
        );
    }
}

#[test]
fn a_transport_failure_does_not_echo_the_command_arguments() {
    let mut settings = well_formed();
    settings.fail_at = Some(2);
    let result = run(settings);
    let detail = result.reason().detail().unwrap_or_default();
    assert!(
        !detail.contains("http://") && !detail.contains("[data-test-ready]"),
        "a transport detail must not echo command arguments: {detail}"
    );
}

#[test]
fn two_pools_share_one_process_wide_active_case() {
    let first_root = TempDir::new().expect("the first scratch root should exist");
    let second_root = TempDir::new().expect("the second scratch root should exist");
    let (started, started_events) = mpsc::channel();
    let (release, release_events) = mpsc::channel();
    let blocking = Arc::new(BlockingRunner {
        started,
        release: Mutex::new(release_events),
    });
    let blocking_runner: Arc<dyn ProcessRunner> = Arc::clone(&blocking) as Arc<dyn ProcessRunner>;
    let gate = Arc::new(super::super::admission::SharedAdmission::default());
    let first = gated_adapter(first_root.path().to_path_buf(), blocking_runner, &gate);
    let second = gated_adapter(
        second_root.path().to_path_buf(),
        FakeRunner::new(Mode::WellFormed(well_formed())),
        &gate,
    );
    std::thread::scope(|scope| {
        let active = scope.spawn(|| measure(&first));
        started_events
            .recv_timeout(std::time::Duration::from_secs(10))
            .expect("the first pool should reach the runner");
        let contender = measure(&second);
        release.send(()).expect("the release should be delivered");
        active.join().expect("the active case should finish");
        assert_eq!(
            contender.reason().name(),
            "busy",
            "a second pool must not start a concurrent browser tree"
        );
    });
}

fn gated_adapter(
    scratch: std::path::PathBuf,
    runner: Arc<dyn ProcessRunner>,
    gate: &Arc<super::super::admission::SharedAdmission>,
) -> AgentBrowserAdapter {
    AgentBrowserAdapter::with_runner_and_processes(
        AgentBrowserConfig::new(std::path::PathBuf::from("/usr/bin/agent-browser"), scratch),
        runner,
        super::super::Support {
            processes: Arc::new(super::super::ownership::SystemProcessTable),
            directories: Arc::new(super::super::fs::SystemDirectoryOps),
            clock: Arc::new(super::super::trace::SystemClock),
            admission: Arc::clone(gate) as Arc<dyn super::super::admission::Admission>,
        },
    )
}
