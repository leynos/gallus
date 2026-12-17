//! Shared process signalling for the adapter and its cleanup path.
//!
//! Both the bounded process runner and the survivor cleanup send signals with
//! the system `kill` command. Keeping the construction here prevents the two
//! call sites from drifting on argument order or output suppression.

use std::process::{Command, Stdio};

/// The system `kill` command.
///
/// An absolute path is deliberate: these calls run with a fixed `PATH` on
/// behalf of an owned process tree, so a PATH lookup could reach a different
/// binary. Signalling remains fire-and-forget; a failed send is not recoverable
/// here and the caller's survivor scan reports the consequence.
const KILL: &str = "/bin/kill";

fn send(arguments: &[&str]) {
    drop(
        Command::new(KILL)
            .args(arguments)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status(),
    );
}

pub(crate) fn signal(signal: &str, pid: u32) { send(&[signal, &pid.to_string()]); }

pub(crate) fn kill_group(pid: u32) { send(&["-KILL", &format!("-{pid}")]); }
