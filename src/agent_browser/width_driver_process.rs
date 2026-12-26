//! Process runner tests for caps, timeouts, and missing executables.

use std::{
    ffi::OsString,
    thread,
    time::{Duration, Instant},
};

#[cfg(target_os = "linux")]
use super::guard::ChildGuard;
use crate::{
    agent_browser::process::{
        Deadline,
        ProcessRunner,
        ProcessSpec,
        STREAM_LIMIT,
        StartedEvent,
        SystemRunner,
    },
    case::{BatchOutcome, CancellationToken, MeasurementFailure},
};

fn process_spec(program: &str, arguments: &[&str], deadline: Duration) -> ProcessSpec {
    ProcessSpec {
        program: std::path::PathBuf::from(program),
        arguments: arguments
            .iter()
            .map(|argument| OsString::from(*argument))
            .collect(),
        environment: vec![(OsString::from("PATH"), OsString::from("/usr/bin:/bin"))],
        working_directory: None,
        stdin: Vec::new(),
        deadline: Deadline::after(deadline),
        cancellation: None,
        started_event: None,
    }
}

fn marker_spec(marker: &std::path::Path) -> ProcessSpec {
    let script = "printf spawned > \"$1\"";
    process_spec(
        "/bin/sh",
        &[
            "-c",
            script,
            "sh",
            marker.to_str().expect("the marker path must be UTF-8"),
        ],
        Duration::ZERO,
    )
}

#[test]
fn an_expired_launch_is_rejected_without_spawning_a_child() {
    let root = tempfile::TempDir::new().expect("the scratch root should exist");
    let marker = root.path().join("spawned");
    let outcome = SystemRunner::default().run(&marker_spec(&marker));
    assert!(
        matches!(
            outcome,
            Err(MeasurementFailure::Timeout { ref phase }) if phase == "batch"
        ),
        "an expired process launch must time out before spawning: {outcome:?}"
    );
    assert!(
        !marker.exists(),
        "an expired process launch must not create the child marker: {}",
        marker.display()
    );
}

#[test]
fn cancellation_outranks_an_expired_launch_without_spawning() {
    let root = tempfile::TempDir::new().expect("the scratch root should exist");
    let marker = root.path().join("spawned");
    let token = CancellationToken::new();
    token.cancel();
    let mut spec = marker_spec(&marker);
    spec.cancellation = Some(token);
    let outcome = SystemRunner::default().run(&spec);
    assert!(
        matches!(
            outcome,
            Err(MeasurementFailure::Cancelled {
                batch: BatchOutcome::Unobserved
            })
        ),
        "cancellation must outrank an expired launch: {outcome:?}"
    );
    assert!(
        !marker.exists(),
        "a cancelled expired launch must not create the child marker: {}",
        marker.display()
    );
}

#[test]
fn the_process_runner_bounds_each_stream() {
    let spec = process_spec(
        "/bin/sh",
        &["-c", "head -c 70000 /dev/zero"],
        Duration::from_secs(5),
    );
    let output = SystemRunner::default()
        .run(&spec)
        .expect("the shell should run");
    assert!(
        output.is_truncated,
        "a stream above the cap must be reported as truncated"
    );
    assert_eq!(
        output.stdout.len(),
        STREAM_LIMIT,
        "the retained stream must stop at the cap"
    );
}

#[test]
fn the_process_runner_reaps_a_timeout() {
    let spec = process_spec("/bin/sh", &["-c", "sleep 5"], Duration::from_millis(100));
    let started = std::time::Instant::now();
    let outcome = SystemRunner::default().run(&spec);
    let message = format!("a sleeping child must time out: {outcome:?}");
    assert!(
        matches!(
            outcome,
            Err(MeasurementFailure::Timeout {
                phase
            }) if phase == "batch"
        ),
        "{message}"
    );
    assert!(
        started.elapsed() < Duration::from_secs(3),
        "the killed child must not outlive its grace period"
    );
}

#[test]
fn a_missing_program_is_unavailable() {
    let spec = process_spec("/no/such/program", &[], Duration::from_secs(1));
    assert!(
        matches!(
            SystemRunner::default().run(&spec),
            Err(MeasurementFailure::Unavailable(_))
        ),
        "a missing executable is an unavailable runtime"
    );
}

#[test]
fn a_descendant_holding_the_streams_open_is_a_transport_failure() {
    let spec = process_spec(
        "/bin/sh",
        &["-c", "(sleep 10) & exit 0"],
        Duration::from_secs(5),
    );
    let started = Instant::now();
    let outcome = SystemRunner::default().run(&spec);
    assert!(
        matches!(
            outcome,
            Err(MeasurementFailure::Transport(ref detail))
                if detail.contains("output streams")
        ),
        "a descendant that keeps the pipes open must not become a timeout: {outcome:?}"
    );
    assert!(
        started.elapsed() < Duration::from_secs(5),
        "stream collection must stay within its bounded grace period"
    );
}

#[test]
fn a_nonzero_exit_with_open_streams_retains_the_failed_batch() {
    let spec = process_spec(
        "/bin/sh",
        &["-c", "(sleep 10) & exit 7"],
        Duration::from_secs(5),
    );
    let outcome = SystemRunner::default().run_observed(&spec);
    let Err(failure) = outcome else {
        panic!("a child leaving its streams open must fail: {outcome:?}");
    };
    assert_eq!(
        failure.observed_batch(),
        BatchOutcome::Failed,
        "a non-zero exit must survive a collection failure: {failure:?}"
    );
    assert!(
        matches!(
            failure.failure(),
            MeasurementFailure::Transport(detail) if detail.contains("output streams")
        ),
        "the collection failure must remain a transport failure: {failure:?}"
    );
}

#[test]
fn a_lingering_descendant_is_bounded_by_the_collection_grace() {
    // Even with a long declared deadline, a descendant that holds the pipe open
    // after the child exits must not keep the run alive for the whole deadline:
    // collection is capped by the short post-exit grace.
    let spec = process_spec(
        "/bin/sh",
        &["-c", "(sleep 30) & exit 0"],
        Duration::from_secs(20),
    );
    let started = Instant::now();
    let outcome = SystemRunner::default().run(&spec);
    assert!(
        matches!(
            outcome,
            Err(MeasurementFailure::Transport(ref detail))
                if detail.contains("output streams")
        ),
        "a lingering descendant must surface as a bounded transport failure: {outcome:?}"
    );
    assert!(
        started.elapsed() < Duration::from_secs(10),
        "collection must be capped by the grace, not the declared deadline: took {:?}",
        started.elapsed()
    );
}

/// The full review scenario: an owned descendant that inherits the lease
/// environment holds a pipe open while the short-lived command exits, and an
/// unrelated process carries the same namespace in its arguments. The owned
/// descendant must be found and terminated, the stranger must be left alone but
/// block reuse, and only a verified clean scan may declare the slot reusable.
#[cfg(target_os = "linux")]
#[test]
fn an_owned_pipe_holder_and_a_namespaced_stranger_are_told_apart() {
    use super::super::ownership::{CaseOwnership, ProcessTable, SystemProcessTable};

    let namespace = format!("gallus-mixed-{}-{}", std::process::id(), line!());
    // An owned descendant: it inherits the lease environment value the daemon
    // sets, holds a pipe open (its stdout is a pipe the parent keeps alive), and
    // ignores TERM so only the escalation reaches it.
    let mut owned = ChildGuard::new(
        std::process::Command::new("/bin/sh")
            .args(["-c", "trap '' TERM; while :; do sleep 1; done"])
            .env("AGENT_BROWSER_SESSION", &namespace)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::null())
            .spawn()
            .expect("the owned descendant should start"),
    );
    // An unrelated process that names the namespace in its arguments but does
    // not inherit the lease environment, standing in for a stranger whose
    // command line merely mentions the session.
    let mut stranger = ChildGuard::new(
        std::process::Command::new("/bin/sh")
            .args([
                "-c",
                "trap '' TERM; while :; do sleep 1; done",
                namespace.as_str(),
            ])
            .env_clear()
            .env("PATH", "/usr/bin:/bin")
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .expect("the stranger process should start"),
    );
    let ownership = CaseOwnership::new(&namespace, &namespace, Vec::new());
    let table = SystemProcessTable;
    let scan = table
        .scan(&ownership)
        .expect("the process scan should succeed");
    assert!(
        scan.owned.contains(&owned.id()),
        "the environment-bearing descendant is owned: {scan:?}"
    );
    assert!(
        scan.unverified.contains(&stranger.id()) && !scan.owned.contains(&stranger.id()),
        "the stranger is labelled but never owned: {scan:?}"
    );
    // Terminating the verified set kills the owned descendant and leaves the
    // stranger untouched.
    table
        .terminate(&scan.owned, Duration::from_millis(200))
        .expect("the verified owned set should be signalled");
    assert!(
        owned
            .wait_timeout(Duration::from_secs(5))
            .expect("the owned descendant is reapable")
            .is_some(),
        "the owned descendant must be terminated"
    );
    assert!(
        stranger
            .try_wait()
            .expect("the stranger is inspectable")
            .is_none(),
        "the unrelated process must be left alone"
    );
    // The stranger keeps the slot from being certified clean until it is gone.
    // A TERM-ignoring child can outlive the terminate grace by a scheduling
    // moment, so the scan is polled until it settles rather than sampled once.
    let settle = Instant::now() + Duration::from_secs(10);
    loop {
        let recheck = table.scan(&ownership).expect("the rescan should succeed");
        if recheck.owned.is_empty() && !recheck.unverified.is_empty() {
            break;
        }
        assert!(
            Instant::now() < settle,
            "the owned descendant never cleared and the stranger never blocked reuse: {recheck:?}"
        );
        thread::sleep(Duration::from_millis(50));
    }
    stranger.kill_and_reap();
}

#[test]
fn a_cancellation_with_failed_teardown_is_not_reported_as_clean() {
    use super::super::process_outcome::{Collection, WaitOutcome, resolve};

    let cancelled = WaitOutcome::classify_cancelled_for_test();
    let outcome = resolve(
        cancelled,
        Collection::Open {
            teardown: Err("kill denied".to_owned()),
            cancelled: true,
        },
    );
    let Err(failure) = outcome else {
        panic!("an unconfirmed teardown after cancellation must fail: {outcome:?}");
    };
    assert!(
        matches!(
            failure.failure(),
            MeasurementFailure::Transport(detail)
                if detail.contains("cancellation") && detail.contains("kill denied")
        ),
        "an unconfirmed teardown after cancellation must stay a transport failure: {failure:?}"
    );
}

#[test]
fn a_cancelled_drain_reports_cancellation() {
    use super::super::process_outcome::{Collection, WaitOutcome, resolve};

    let completed = WaitOutcome::classify_for_test(Some(0));
    let outcome = resolve(
        completed,
        Collection::Open {
            teardown: Ok(()),
            cancelled: true,
        },
    );
    let Err(failure) = outcome else {
        panic!("a cancelled collection must report cancellation: {outcome:?}");
    };
    assert!(
        matches!(failure.failure(), MeasurementFailure::Cancelled { .. }),
        "a cancelled collection must not turn a completed child into a transport error: \
         {failure:?}"
    );
}

#[tracing_test::traced_test]
#[test]
fn a_start_event_requires_confirmed_input_handoff() {
    let mut spec = process_spec("/bin/sh", &["-c", "exit 0"], Duration::from_secs(5));
    // The child exits without reading a request larger than a pipe buffer, so
    // the writer cannot confirm handoff; the event must not claim the stage
    // started.
    spec.stdin = vec![b'x'; STREAM_LIMIT.saturating_mul(32)];
    spec.started_event = Some(StartedEvent {
        adapter_id: 7,
        generation: 1,
        stage: "readiness",
    });
    let outcome = SystemRunner::default()
        .run(&spec)
        .expect("the quickly exiting child should still be collected");
    assert_eq!(
        outcome.status,
        Some(0),
        "the child exit must be observed independently of the failed write"
    );
    assert!(
        !logs_contain("browser batch started"),
        "a start event must not be emitted before confirmed input handoff"
    );
}
