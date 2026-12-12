//! Detection and termination of an owned case's surviving processes.
//!
//! The adapter gives every case a unique namespace. After `close`, any
//! surviving process whose command line contains that namespace is owned by the
//! case and is terminated before the slot may be reused. The scan reads only
//! this user's `/proc` entries; an unreadable entry is not evidence either way
//! and is skipped. All ambient `/proc` and `kill` access is isolated here behind
//! the injected `ProcessTable`.

use std::{
    ffi::OsString,
    thread,
    time::{Duration, Instant},
};

use cap_std::{ambient_authority, fs::Dir};

use super::{
    AgentBrowserAdapter,
    lease::{Lease, environment},
    process::ProcessSpec,
    trace::{elapsed_millis, failure_category},
};
use crate::case::MeasurementFailure;

/// The process inspection and termination operations the adapter depends on.
pub(crate) trait ProcessTable: Send + Sync {
    /// Returns the living processes whose command line names the namespace.
    fn survivors(&self, namespace: &str) -> Result<Vec<u32>, String>;

    /// Sends TERM to the processes, then KILL to any that survive `grace`.
    fn terminate(&self, namespace: &str, processes: &[u32], grace: Duration);
}

/// The production process table backed by `/proc` and `kill`.
pub(crate) struct SystemProcessTable;

impl ProcessTable for SystemProcessTable {
    fn survivors(&self, namespace: &str) -> Result<Vec<u32>, String> { survivors(namespace) }

    fn terminate(&self, namespace: &str, processes: &[u32], grace: Duration) {
        terminate(namespace, processes, grace);
    }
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

/// Sends TERM to the processes, then KILL to any that survive `grace`.
pub(crate) fn terminate(namespace: &str, processes: &[u32], grace: Duration) {
    for pid in processes {
        super::termination::signal("-TERM", *pid);
    }
    thread::sleep(grace);
    if let Ok(remaining) = survivors(namespace) {
        for pid in remaining {
            super::termination::signal("-KILL", pid);
        }
    }
}

impl AgentBrowserAdapter {
    pub(super) fn inspect_survivors(&self, namespace: &str) -> Option<MeasurementFailure> {
        let processes = match self.scan_survivors(namespace) {
            Ok(processes) => processes,
            Err(failure) => return Some(failure),
        };
        if processes.is_empty() {
            return None;
        }
        self.processes
            .terminate(namespace, &processes, self.config.survivor_grace);
        self.remaining_survivors(namespace)
    }

    fn scan_survivors(&self, namespace: &str) -> Result<Vec<u32>, MeasurementFailure> {
        self.processes.survivors(namespace).map_err(|error| {
            tracing::warn!(
                adapter_id = self.id,
                category = "survivor_scan",
                "cannot inspect owned processes"
            );
            MeasurementFailure::Cleanup(format!("cannot inspect owned processes: {error}"))
        })
    }

    fn remaining_survivors(&self, namespace: &str) -> Option<MeasurementFailure> {
        match self.scan_survivors(namespace) {
            Ok(remaining) => self.survivor_state(&remaining),
            Err(failure) => Some(failure),
        }
    }

    fn survivor_state(&self, remaining: &[u32]) -> Option<MeasurementFailure> {
        if remaining.is_empty() {
            return None;
        }
        tracing::warn!(
            adapter_id = self.id,
            category = "survivor_scan",
            survivors = remaining.len(),
            "owned processes survived close"
        );
        Some(MeasurementFailure::Cleanup(format!(
            "{} owned processes survived close",
            remaining.len()
        )))
    }
}

impl AgentBrowserAdapter {
    pub(super) fn cleanup(&self, lease: &Lease) -> Option<MeasurementFailure> {
        let started = Instant::now();
        let span = tracing::info_span!(
            "agent_browser.cleanup",
            adapter_id = self.id,
            generation = lease.generation
        );
        let _cleanup_span = span.enter();
        let failure = self.compose_cleanup(lease);
        self.emit_cleanup(lease, failure.as_ref(), started);
        failure
    }

    fn compose_cleanup(&self, lease: &Lease) -> Option<MeasurementFailure> {
        self.close_session(lease)
            .or_else(|| self.inspect_survivors(&lease.namespace))
            .or_else(|| remove_case_directory(&self.config.scratch_root, &lease.name, &lease.base))
            .or_else(|| {
                remove_case_directory(
                    &self.config.runtime_root,
                    &lease.runtime_name,
                    &lease.runtime,
                )
            })
    }

    fn emit_cleanup(&self, lease: &Lease, failure: Option<&MeasurementFailure>, started: Instant) {
        match failure {
            Some(error) => self.emit_cleanup_failure(lease, error, started),
            None => self.emit_cleanup_success(lease, started),
        }
    }

    fn emit_cleanup_failure(&self, lease: &Lease, error: &MeasurementFailure, started: Instant) {
        tracing::warn!(
            adapter_id = self.id,
            generation = lease.generation,
            phase = "cleanup",
            category = failure_category(error),
            elapsed_ms = elapsed_millis(started),
            "browser cleanup failed"
        );
    }

    fn emit_cleanup_success(&self, lease: &Lease, started: Instant) {
        tracing::debug!(
            adapter_id = self.id,
            generation = lease.generation,
            phase = "cleanup",
            elapsed_ms = elapsed_millis(started),
            "browser cleanup completed"
        );
    }

    fn close_session(&self, lease: &Lease) -> Option<MeasurementFailure> {
        let spec = ProcessSpec {
            program: self.config.executable.clone(),
            arguments: vec![
                OsString::from("--session"),
                OsString::from(&lease.session),
                OsString::from("--namespace"),
                OsString::from(&lease.namespace),
                OsString::from("close"),
            ],
            environment: environment(lease),
            working_directory: Some(lease.base.clone()),
            stdin: Vec::new(),
            deadline: self.config.cleanup_budget,
        };
        match self.runner.run(&spec) {
            Ok(output) if output.status == Some(0) => None,
            Ok(output) => Some(MeasurementFailure::Cleanup(format!(
                "close exited with status {:?}; diagnostics suppressed",
                output.status
            ))),
            Err(error) => Some(MeasurementFailure::Cleanup(error.to_string())),
        }
    }
}

fn remove_case_directory(
    root: &std::path::Path,
    name: &str,
    label: &std::path::Path,
) -> Option<MeasurementFailure> {
    Dir::open_ambient_dir(root, ambient_authority())
        .and_then(|directory| directory.remove_dir_all(name))
        .err()
        .map(|error| {
            MeasurementFailure::Cleanup(format!("cannot remove {}: {error}", label.display()))
        })
}
