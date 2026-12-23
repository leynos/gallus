//! Shared process signalling for the adapter and its cleanup path.
//!
//! Both the bounded process runner and the survivor cleanup send signals with
//! the system `kill` command. Keeping the construction here prevents the two
//! call sites from drifting on argument order or output suppression. Spawn
//! errors and non-zero exits are returned so teardown cannot silently claim a
//! signal was delivered; a target that vanished before the signal is benign,
//! but an unreadable `/proc` probe is not proof of absence.

use std::{
    io::ErrorKind,
    process::{Command, Stdio},
};

use cap_std::{ambient_authority, fs::Dir};

/// The system `kill` command.
///
/// An absolute path is deliberate: these calls run with a fixed `PATH` on
/// behalf of an owned process tree, so a PATH lookup could reach a different
/// binary.
const KILL: &str = "/bin/kill";

/// The escaped errno for a process that no longer exists.
const ESRCH: i32 = 3;

#[derive(Clone, Copy)]
enum Target {
    Process(u32),
    Group(u32),
}

/// What one `/proc/<pid>` stat read established about its process group.
enum GroupProbe {
    /// The entry vanished before it could be read.
    Gone,
    /// The entry or its stat fields could not be read reliably.
    Unreadable,
    /// The entry's process group identifier.
    Group(u32),
}

fn send(arguments: &[&str], target: Target) -> Result<(), String> {
    send_with(arguments, target, target_vanished)
}

/// Sends one signal and treats a failed exit as benign only when `is_vanished`
/// confirms that the target is absent.
fn send_with(
    arguments: &[&str],
    target: Target,
    is_vanished: fn(Target) -> bool,
) -> Result<(), String> {
    let status = Command::new(KILL)
        .args(arguments)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map_err(|error| format!("cannot run {KILL}: {error}"))?;
    if status.success() {
        return Ok(());
    }
    if is_vanished(target) {
        Ok(())
    } else {
        Err(format!("{KILL} exited with {status}"))
    }
}

fn target_vanished(target: Target) -> bool {
    match target {
        Target::Process(pid) => process_vanished(pid),
        Target::Group(pgid) => !process_group_exists(pgid),
    }
}

pub(crate) fn signal(signal: &str, pid: u32) -> Result<(), String> {
    send(&[signal, &pid.to_string()], Target::Process(pid))
}

pub(crate) fn kill_group(pid: u32) -> Result<(), String> {
    // `--` keeps procps-ng from parsing the negative process-group operand as
    // an option; util-linux accepts the same form.
    send(&["-KILL", "--", &format!("-{pid}")], Target::Group(pid))
}

/// Reports whether a process is confirmed absent from `/proc`.
///
/// Only `NotFound` and `ESRCH` confirm absence. A permission refusal or another
/// probe failure leaves the target's existence unconfirmed, so the failed
/// signal is still reported to the caller.
fn process_vanished(pid: u32) -> bool {
    match Dir::open_ambient_dir(format!("/proc/{pid}"), ambient_authority()) {
        Ok(_) => false,
        Err(error) => is_gone(&error),
    }
}

/// Reports whether any process belongs to the process group `pgid`, or whether
/// that absence could not be established reliably.
pub(super) fn process_group_exists(pgid: u32) -> bool {
    let Ok(proc_dir) = Dir::open_ambient_dir("/proc", ambient_authority()) else {
        return true;
    };
    let Ok(entries) = proc_dir.entries() else {
        return true;
    };
    for raw_entry in entries {
        let Ok(entry) = raw_entry else {
            return true;
        };
        let Ok(name) = entry.file_name().into_string() else {
            continue;
        };
        if name.parse::<u32>().is_err() {
            continue;
        }
        match probe_group(&proc_dir, &name) {
            GroupProbe::Unreadable => return true,
            GroupProbe::Group(group) if group == pgid => return true,
            GroupProbe::Gone | GroupProbe::Group(_) => {}
        }
    }
    false
}

fn probe_group(proc_dir: &Dir, name: &str) -> GroupProbe {
    let directory = match proc_dir.open_dir(name) {
        Ok(directory) => directory,
        Err(error) if is_gone(&error) => return GroupProbe::Gone,
        Err(_) => return GroupProbe::Unreadable,
    };
    let bytes = match directory.read("stat") {
        Ok(bytes) => bytes,
        Err(error) if is_gone(&error) => return GroupProbe::Gone,
        Err(_) => return GroupProbe::Unreadable,
    };
    let Ok(stat) = String::from_utf8(bytes) else {
        return GroupProbe::Unreadable;
    };
    let Some(tail) = stat
        .rfind(')')
        .and_then(|end| stat.get(end.saturating_add(1)..))
    else {
        return GroupProbe::Unreadable;
    };
    let group = tail
        .split_whitespace()
        .nth(2)
        .and_then(|value| value.parse::<u32>().ok());
    group.map_or(GroupProbe::Unreadable, GroupProbe::Group)
}

pub(super) fn is_gone(error: &std::io::Error) -> bool {
    matches!(error.kind(), ErrorKind::NotFound) || error.raw_os_error() == Some(ESRCH)
}

#[cfg(test)]
mod tests {
    //! Tests for signalling failure reporting.

    use std::io::{Error, ErrorKind};

    use super::{ESRCH, Target, is_gone, send_with};

    fn never_vanished(_: Target) -> bool { false }

    fn always_vanished(_: Target) -> bool { true }

    #[test]
    fn a_failed_kill_exit_is_reported() {
        let pid = std::process::id();
        let error = send_with(
            &["-NOT-A-SIGNAL", &pid.to_string()],
            Target::Process(pid),
            never_vanished,
        )
        .expect_err("an invalid signal must surface the kill exit status");
        assert!(
            error.contains("exited with"),
            "the failure must report the kill exit: {error}"
        );
    }

    #[test]
    fn a_failed_kill_exit_for_a_confirmed_vanished_target_is_benign() {
        let pid = std::process::id();
        let outcome = send_with(
            &["-NOT-A-SIGNAL", &pid.to_string()],
            Target::Process(pid),
            always_vanished,
        );
        assert!(
            outcome.is_ok(),
            "a confirmed vanished target must absorb the failed signal: {outcome:?}"
        );
    }

    #[test]
    fn only_not_found_and_esrch_confirm_absence() {
        let missing = Error::from(ErrorKind::NotFound);
        let denied = Error::from(ErrorKind::PermissionDenied);
        let esrch = Error::from_raw_os_error(ESRCH);
        assert!(is_gone(&missing), "a missing proc entry confirms absence");
        assert!(
            !is_gone(&denied),
            "an unreadable proc entry must not confirm absence"
        );
        assert!(is_gone(&esrch), "ESRCH confirms that the process vanished");
    }
}
