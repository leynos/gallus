//! Pre-launch reaping-owner admission regressions.

use std::{path::PathBuf, time::Duration};

use super::{
    super::{
        process::{Deadline, ProcessSpec},
        trace::SystemClock,
    },
    launch_with_owner,
};
use crate::case::MeasurementFailure;

#[test]
fn refused_reaping_owner_prevents_child_launch() {
    let root = tempfile::tempdir().expect("the test directory should exist");
    let marker = root.path().join("launched");
    let spec = ProcessSpec {
        program: PathBuf::from("/usr/bin/touch"),
        arguments: vec![marker.as_os_str().to_owned()],
        environment: Vec::new(),
        working_directory: None,
        stdin: Vec::new(),
        deadline: Deadline::after(Duration::from_secs(30)),
        cancellation: None,
        started_event: None,
    };
    let result = launch_with_owner(&spec, &SystemClock, || {
        Err(std::io::Error::other("injected owner start failure"))
    });
    let failure = match result {
        Err(failure) => failure,
        Ok(mut launch) => {
            launch
                .child
                .wait()
                .expect("an unexpectedly launched child must be reaped");
            panic!("a refused reaping owner must reject the launch");
        }
    };
    assert!(
        matches!(failure.failure(), MeasurementFailure::Transport(detail)
            if detail.contains("injected owner start failure")),
        "the launch must preserve the owner-start failure: {:?}",
        failure.failure()
    );
    assert!(
        !failure.is_launched() && !marker.exists(),
        "a refused reaping owner must not launch the child or create its marker"
    );
}
