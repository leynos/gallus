//! Adapter failure-path tests.
//!
//! These tests use the parent module's synthesising runner and helpers.

use std::{
    process::{Command, Stdio},
    sync::{Arc, Mutex, atomic::Ordering, mpsc},
    time::Duration,
};

use cap_std::{ambient_authority, fs::Dir};
use wait_timeout::ChildExt;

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

#[test]
fn an_existing_socket_directory_rolls_back_the_case_directory() {
    let root = TempDir::new().expect("the scratch root should exist");
    let runner = FakeRunner::new(Mode::WellFormed(well_formed()));
    let adapter = adapter(runner, &root);
    let generation = 1;
    let serial = adapter.serial.load(Ordering::Relaxed);
    let unique = format!(
        "{}-{}-{generation}-{serial}",
        std::process::id(),
        adapter.id
    );
    let case_name = format!("case-{unique}");
    let runtime_name = format!("gallus-{unique}");
    let temp = Dir::open_ambient_dir(std::env::temp_dir(), ambient_authority())
        .expect("the temporary directory should open");
    if temp.exists(&runtime_name) {
        temp.remove_dir_all(&runtime_name)
            .expect("a stale test socket directory should be removable");
    }
    temp.create_dir(&runtime_name)
        .expect("the test should create the colliding socket directory");
    let failure = adapter
        .lease(generation)
        .expect_err("an existing socket directory must reject the lease");
    assert!(
        matches!(
            failure,
            MeasurementFailure::Unavailable(ref detail)
                if detail.contains("exclusive socket directory")
        ),
        "the collision must be an unavailable runtime: {failure:?}"
    );
    assert!(
        !root.path().join(&case_name).exists(),
        "the case directory must be removed when the socket directory is unavailable"
    );
    temp.remove_dir_all(&runtime_name)
        .expect("the test socket directory should be removable");
}

#[test]
fn a_case_directory_is_created_exclusively() {
    let root = TempDir::new().expect("the scratch root should exist");
    let runner = FakeRunner::new(Mode::WellFormed(well_formed()));
    let adapter = adapter(runner, &root);
    let generation = 1;
    let serial = adapter.serial.load(Ordering::Relaxed);
    let unique = format!(
        "{}-{}-{generation}-{serial}",
        std::process::id(),
        adapter.id
    );
    let case_name = format!("case-{unique}");
    let scratch = Dir::open_ambient_dir(root.path(), ambient_authority())
        .expect("the scratch root should open");
    scratch
        .create_dir(&case_name)
        .expect("the test should create the colliding case directory");
    let failure = adapter
        .lease(generation)
        .expect_err("an existing case directory must reject the lease");
    assert!(
        matches!(
            failure,
            MeasurementFailure::Unavailable(ref detail)
                if detail.contains("exclusive case directory")
        ),
        "the collision must be an unavailable runtime: {failure:?}"
    );
}

#[cfg(target_os = "linux")]
#[test]
fn a_known_survivor_is_found_and_terminated() {
    let namespace = format!("gallus-survivor-{}-{}", std::process::id(), line!());
    let mut child = Command::new("/bin/sh")
        .args([
            "-c",
            "trap '' TERM; while :; do sleep 1; done",
            namespace.as_str(),
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .expect("the survivor process should start");
    let found =
        super::super::cleanup::survivors(&namespace).expect("the process scan should succeed");
    assert!(
        found.contains(&child.id()),
        "the scan must find the process whose command line names the namespace: {found:?}"
    );
    let failure = super::super::inspect_survivors(&namespace);
    assert!(
        failure.is_none(),
        "a terminated survivor must not produce a cleanup failure: {failure:?}"
    );
    let status = child
        .wait_timeout(Duration::from_secs(5))
        .expect("the terminated survivor should be reapable");
    assert!(status.is_some(), "the owned process must be terminated");
    assert!(
        super::super::cleanup::survivors(&namespace)
            .expect("the post-termination scan should succeed")
            .is_empty(),
        "no process naming the namespace may survive termination"
    );
}
