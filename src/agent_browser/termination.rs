//! Shared process signalling for the adapter and its cleanup path.
//!
//! Both the bounded process runner and the survivor cleanup send signals with
//! the system `kill` command. Keeping the construction here prevents the two
//! call sites from drifting on argument order or output suppression.

use std::process::{Command, Stdio};

pub(crate) fn signal(signal: &str, pid: u32) {
    drop(
        Command::new("kill")
            .arg(signal)
            .arg(pid.to_string())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status(),
    );
}

pub(crate) fn kill_group(pid: u32) {
    drop(
        Command::new("kill")
            .arg("-KILL")
            .arg(format!("-{pid}"))
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status(),
    );
}
