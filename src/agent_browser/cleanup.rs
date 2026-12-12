//! Detection and termination of an owned case's surviving processes.
//!
//! The adapter gives every case a unique namespace. After `close`, any
//! surviving process whose command line contains that namespace is owned by the
//! case and is terminated before the slot may be reused. The scan reads only
//! this user's `/proc` entries; an unreadable entry is not evidence either way
//! and is skipped.

use std::{process::Command, thread, time::Duration};

use cap_std::{ambient_authority, fs::Dir};

/// The process inspection and termination operations the adapter depends on.
pub(crate) trait ProcessTable: Send + Sync {
    /// Returns the living processes whose command line names the namespace.
    fn survivors(&self, namespace: &str) -> Result<Vec<u32>, String>;

    /// Sends TERM to the processes, then KILL to any that survive a short grace.
    fn terminate(&self, namespace: &str, processes: &[u32]);
}

/// The production process table backed by `/proc` and `kill`.
pub(crate) struct SystemProcessTable;

impl ProcessTable for SystemProcessTable {
    fn survivors(&self, namespace: &str) -> Result<Vec<u32>, String> { survivors(namespace) }

    fn terminate(&self, namespace: &str, processes: &[u32]) { terminate(namespace, processes); }
}

/// Returns the living processes whose command line names the namespace.
pub(crate) fn survivors(namespace: &str) -> Result<Vec<u32>, String> {
    let proc_dir = Dir::open_ambient_dir("/proc", ambient_authority())
        .map_err(|error| format!("cannot open /proc: {error}"))?;
    let entries = proc_dir
        .entries()
        .map_err(|error| format!("cannot list /proc: {error}"))?;
    let own_pid = std::process::id();
    let needle = namespace.as_bytes();
    let mut found = Vec::new();
    for entry in entries.flatten() {
        let Ok(name) = entry.file_name().into_string() else {
            continue;
        };
        let Ok(pid) = name.parse::<u32>() else {
            continue;
        };
        if pid == own_pid {
            continue;
        }
        let Ok(directory) = proc_dir.open_dir(&name) else {
            continue;
        };
        let Ok(command_line) = directory.read("cmdline") else {
            continue;
        };
        if command_line
            .windows(needle.len())
            .any(|window| window == needle)
        {
            found.push(pid);
        }
    }
    found.sort_unstable();
    found.dedup();
    Ok(found)
}

/// Sends TERM to the processes, then KILL to any that survive a short grace.
pub(crate) fn terminate(namespace: &str, processes: &[u32]) {
    for pid in processes {
        signal("-TERM", *pid);
    }
    thread::sleep(Duration::from_millis(200));
    if let Ok(remaining) = survivors(namespace) {
        for pid in remaining {
            signal("-KILL", pid);
        }
    }
}

fn signal(name: &str, pid: u32) {
    drop(
        Command::new("kill")
            .arg(name)
            .arg(pid.to_string())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status(),
    );
}
