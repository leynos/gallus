//! Shared process signalling for the adapter and its cleanup path.
//!
//! Both the bounded process runner and the survivor cleanup send signals with
//! the system `kill` command. Keeping the construction here prevents the two
//! call sites from drifting on argument order or output suppression. Spawn
//! errors and non-zero exits are returned so teardown cannot silently claim a
//! signal was delivered; a target that vanished before the signal is benign.

use std::process::{Command, Stdio};

use cap_std::{ambient_authority, fs::Dir};

/// The system `kill` command.
///
/// An absolute path is deliberate: these calls run with a fixed `PATH` on
/// behalf of an owned process tree, so a PATH lookup could reach a different
/// binary.
const KILL: &str = "/bin/kill";

#[derive(Clone, Copy)]
enum Target {
    Process(u32),
    Group(u32),
}

fn send(arguments: &[&str], target: Target) -> Result<(), String> {
    let status = Command::new(KILL)
        .args(arguments)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map_err(|error| format!("cannot run {KILL}: {error}"))?;
    if status.success() {
        return Ok(());
    }
    let vanished = match target {
        Target::Process(pid) => !process_exists(pid),
        Target::Group(pgid) => !process_group_exists(pgid),
    };
    if vanished {
        Ok(())
    } else {
        Err(format!("{KILL} exited with {status}"))
    }
}

pub(crate) fn signal(signal: &str, pid: u32) -> Result<(), String> {
    send(&[signal, &pid.to_string()], Target::Process(pid))
}

pub(crate) fn kill_group(pid: u32) -> Result<(), String> {
    send(&["-KILL", &format!("-{pid}")], Target::Group(pid))
}

fn process_exists(pid: u32) -> bool {
    Dir::open_ambient_dir(format!("/proc/{pid}"), ambient_authority()).is_ok()
}

/// Reports whether any process still belongs to the process group `pgid`.
fn process_group_exists(pgid: u32) -> bool {
    let Ok(proc_dir) = Dir::open_ambient_dir("/proc", ambient_authority()) else {
        return true;
    };
    let Ok(entries) = proc_dir.entries() else {
        return true;
    };
    entries.flatten().any(|entry| {
        let Ok(name) = entry.file_name().into_string() else {
            return false;
        };
        if name.parse::<u32>().is_err() {
            return false;
        }
        let Ok(directory) = proc_dir.open_dir(&name) else {
            return false;
        };
        let Ok(bytes) = directory.read("stat") else {
            return false;
        };
        let Ok(stat) = String::from_utf8(bytes) else {
            return false;
        };
        let Some(tail) = stat.rfind(')').and_then(|end| stat.get(end + 1..)) else {
            return false;
        };
        tail.split_whitespace()
            .nth(2)
            .and_then(|value| value.parse::<u32>().ok())
            == Some(pgid)
    })
}

#[cfg(test)]
mod tests {
    //! Tests for signalling failure reporting.

    use super::{Target, send};

    #[test]
    fn a_failed_kill_exit_is_reported() {
        let pid = std::process::id();
        let error = send(&["-NOT-A-SIGNAL", &pid.to_string()], Target::Process(pid))
            .expect_err("an invalid signal must surface the kill exit status");
        assert!(
            error.contains("exited with"),
            "the failure must report the kill exit: {error}"
        );
    }
}
