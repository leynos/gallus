//! Process runner tests for caps, timeouts, and missing executables.

use std::{
    ffi::OsString,
    time::{Duration, Instant},
};

use crate::{
    agent_browser::process::{ProcessRunner, ProcessSpec, STREAM_LIMIT, SystemRunner},
    case::MeasurementFailure,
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
        deadline,
    }
}

#[test]
fn the_process_runner_bounds_each_stream() {
    let spec = process_spec(
        "/bin/sh",
        &["-c", "head -c 70000 /dev/zero"],
        Duration::from_secs(5),
    );
    let output = SystemRunner.run(&spec).expect("the shell should run");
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
    let outcome = SystemRunner.run(&spec);
    assert!(
        matches!(
            outcome,
            Err(MeasurementFailure::Timeout {
                phase
            }) if phase == "batch"
        ),
        "a sleeping child must time out"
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
            SystemRunner.run(&spec),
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
    let outcome = SystemRunner.run(&spec);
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
