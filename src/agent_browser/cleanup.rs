//! Detection and termination of an owned case's surviving processes.
//!
//! The adapter gives every case a unique namespace. After `close`, any
//! surviving process whose command line contains that namespace is owned by the
//! case and is terminated before the slot may be reused. The scan reads only
//! this user's `/proc` entries; an unreadable entry is not evidence either way
//! and is skipped. All ambient `/proc` and `kill` access is isolated here behind
//! the injected `ProcessTable`.

use std::{
    thread,
    time::{Duration, Instant},
};

use cap_std::{ambient_authority, fs::Dir};

use super::{
    AgentBrowserAdapter,
    lease::Lease,
    trace::{elapsed_millis, elapsed_millis_f64, failure_category},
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

struct CleanupEvent {
    failed: bool,
    category: &'static str,
}

impl CleanupEvent {
    fn new(failure: Option<&MeasurementFailure>) -> Self {
        failure.map_or(
            Self {
                failed: false,
                category: "none",
            },
            |error| Self {
                failed: true,
                category: failure_category(error),
            },
        )
    }

    #[expect(
        clippy::cognitive_complexity,
        reason = "tracing macros expand to many branches; the two fixed levels share one field set"
    )]
    fn emit(self, adapter_id: u64, generation: u64, started: Instant) {
        metrics::histogram!(
            "gallus.browser.cleanup.duration_ms",
            "phase" => "cleanup",
            "category" => self.category
        )
        .record(elapsed_millis_f64(started));
        if self.failed {
            tracing::warn!(
                adapter_id,
                generation,
                phase = "cleanup",
                outcome = "failed",
                category = self.category,
                elapsed_ms = elapsed_millis(started),
                "browser cleanup finished"
            );
        } else {
            tracing::debug!(
                adapter_id,
                generation,
                phase = "cleanup",
                outcome = "completed",
                category = self.category,
                elapsed_ms = elapsed_millis(started),
                "browser cleanup finished"
            );
        }
    }
}

/// Returns the living processes whose command line names the namespace.
///
/// Ownership is decided per NUL-separated argument: a process is owned only
/// when one whole argument equals the namespace, or equals the session name
/// `<namespace>`. A page URL that merely contains the namespace is not owned.
/// A `/proc` entry that vanishes between listing and reading is skipped as
/// gone; any other inspection failure is reported.
pub(crate) fn survivors(namespace: &str) -> Result<Vec<u32>, String> {
    let proc_dir = Dir::open_ambient_dir("/proc", ambient_authority())
        .map_err(|error| format!("cannot open /proc: {error}"))?;
    let entries = proc_dir
        .entries()
        .map_err(|error| format!("cannot list /proc: {error}"))?;
    let own_pid = std::process::id();
    let mut found = Vec::new();
    for raw_entry in entries {
        let entry = raw_entry.map_err(|error| format!("cannot read a /proc entry: {error}"))?;
        let Ok(name) = entry.file_name().into_string() else {
            continue;
        };
        let Ok(pid) = name.parse::<u32>() else {
            continue;
        };
        if pid == own_pid {
            continue;
        }
        let directory = match proc_dir.open_dir(&name) {
            Ok(directory) => directory,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
            Err(error) => return Err(format!("cannot open /proc/{name}: {error}")),
        };
        let command_line = match directory.read("cmdline") {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
            Err(error) => return Err(format!("cannot read /proc/{name}/cmdline: {error}")),
        };
        if is_owned(&command_line, namespace) {
            found.push(pid);
        }
    }
    found.sort_unstable();
    found.dedup();
    Ok(found)
}

/// Reports whether an argument of the command line names this lease.
fn is_owned(command_line: &[u8], namespace: &str) -> bool {
    command_line
        .split(|byte| *byte == 0)
        .any(|argument| argument == namespace.as_bytes())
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
    fn inspect_survivors_within(
        &self,
        namespace: &str,
        grace: Duration,
    ) -> Option<MeasurementFailure> {
        let processes = match self.scan_survivors(namespace) {
            Ok(processes) => processes,
            Err(failure) => return Some(failure),
        };
        if processes.is_empty() {
            return None;
        }
        self.support
            .processes
            .terminate(namespace, &processes, grace);
        self.remaining_survivors(namespace)
    }

    fn scan_survivors(&self, namespace: &str) -> Result<Vec<u32>, MeasurementFailure> {
        self.support
            .processes
            .survivors(namespace)
            .map_err(|error| {
                metrics::counter!(
                    "gallus.browser.survivor_scan.failures",
                    "category" => "scan"
                )
                .increment(1);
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
        metrics::counter!(
            "gallus.browser.survivor_scan.failures",
            "category" => "survivor"
        )
        .increment(1);
        Some(MeasurementFailure::Cleanup(format!(
            "{} owned processes survived close",
            remaining.len()
        )))
    }
}

impl AgentBrowserAdapter {
    fn cleanup_remaining_at(&self, case_started: Instant) -> Duration {
        self.config
            .case_budget
            .saturating_sub(case_started.elapsed())
    }

    pub(super) fn cleanup_at(
        &self,
        lease: &Lease,
        case_started: Instant,
    ) -> Option<MeasurementFailure> {
        let started = self.support.clock.now();
        let span = tracing::info_span!(
            "agent_browser.cleanup",
            adapter_id = self.id,
            generation = lease.generation
        );
        let _cleanup_span = span.enter();
        let failure = self.compose_cleanup(lease, case_started);
        self.emit_cleanup(lease, failure.as_ref(), started);
        failure
    }

    fn compose_cleanup(&self, lease: &Lease, case_started: Instant) -> Option<MeasurementFailure> {
        // Every step runs even when an earlier one fails, so a failed close
        // still removes the scratch and runtime directories.
        let close = self.close_session(lease, self.cleanup_remaining_at(case_started));
        // Survivor termination uses the remaining case budget as its grace, so
        // the whole cleanup stays inside the single 30-second allowance.
        let survivors = self
            .inspect_survivors_within(&lease.namespace, self.cleanup_remaining_at(case_started));
        let scratch = self.remove_case(lease);
        let browser = self.remove_browser(lease);
        let runtime = self.remove_runtime(lease);
        close.or(survivors).or(scratch).or(browser).or(runtime)
    }

    fn emit_cleanup(&self, lease: &Lease, failure: Option<&MeasurementFailure>, started: Instant) {
        let event = CleanupEvent::new(failure);
        event.emit(self.id, lease.generation, started);
    }
}
