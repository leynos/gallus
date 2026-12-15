//! Cleanup orchestration for one case's close, survivors, and directories.
//!
//! The scan that decides what is owned, and the signals that terminate it,
//! live in [`super::ownership`]. This module orders the cleanup steps, keeps
//! every step running even when an earlier one fails, and reports the first
//! failure.

use std::time::{Duration, Instant};

use super::{
    AgentBrowserAdapter,
    lease::Lease,
    ownership::{CaseOwnership, OwnershipScan},
    trace::{elapsed_millis, elapsed_millis_f64, failure_category},
};
use crate::case::MeasurementFailure;

/// The slice of the remaining budget kept back from `close` for the survivor
/// scan and the directory removals that follow it.
const CLEANUP_TAIL: Duration = Duration::from_millis(500);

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

impl AgentBrowserAdapter {
    fn inspect_survivors_within(
        &self,
        ownership: &CaseOwnership,
        remaining: Duration,
    ) -> Option<MeasurementFailure> {
        let scan = match self.scan_survivors(ownership) {
            Ok(scan) => scan,
            Err(failure) => return Some(failure),
        };
        // Verified-owned processes are terminated first, whatever else the
        // scan found, so a labelled stranger cannot strand the real workload.
        // The grace is the configured survivor grace capped by what is left of
        // the budget, never the whole remainder: `terminate` sleeps the grace,
        // so passing the remainder would let a TERM-ignoring survivor consume
        // the case budget before KILL and the removals even run.
        let had_owned = !scan.owned.is_empty();
        if had_owned {
            self.support
                .processes
                .terminate(&scan.owned, self.config.survivor_grace.min(remaining));
        }
        self.cleanup_verdict(&scan, ownership, had_owned)
    }

    /// Decides whether a scan leaves the slot reusable.
    ///
    /// Unverified processes are never signalled — a label in an argument is not
    /// authority to kill — so their presence outranks any survivor the rescan
    /// reports and quarantines the slot instead.
    fn cleanup_verdict(
        &self,
        scan: &OwnershipScan,
        ownership: &CaseOwnership,
        had_owned: bool,
    ) -> Option<MeasurementFailure> {
        if let Some(failure) = unverified_failure(scan) {
            return Some(failure);
        }
        had_owned
            .then(|| self.remaining_survivors(ownership))
            .flatten()
    }

    fn scan_survivors(
        &self,
        ownership: &CaseOwnership,
    ) -> Result<OwnershipScan, MeasurementFailure> {
        self.support.processes.scan(ownership).map_err(|error| {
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

    fn remaining_survivors(&self, ownership: &CaseOwnership) -> Option<MeasurementFailure> {
        match self.scan_survivors(ownership) {
            Ok(scan) => survivor_state(&scan),
            Err(failure) => Some(failure),
        }
    }
}

fn survivor_state(scan: &OwnershipScan) -> Option<MeasurementFailure> {
    if let Some(failure) = unverified_failure(scan) {
        return Some(failure);
    }
    if scan.owned.is_empty() {
        return None;
    }
    tracing::warn!(
        category = "survivor_scan",
        survivors = scan.owned.len(),
        "owned processes survived close"
    );
    metrics::counter!(
        "gallus.browser.survivor_scan.failures",
        "category" => "survivor"
    )
    .increment(1);
    Some(MeasurementFailure::Cleanup(format!(
        "{} owned processes survived close",
        scan.owned.len()
    )))
}

/// A cleanup failure for processes that carry only a label match.
fn unverified_failure(scan: &OwnershipScan) -> Option<MeasurementFailure> {
    if scan.unverified.is_empty() {
        return None;
    }
    metrics::counter!(
        "gallus.browser.survivor_scan.failures",
        "category" => "unverified"
    )
    .increment(1);
    Some(MeasurementFailure::Cleanup(format!(
        "{} processes name the session without verifiable ownership; the slot is not reusable",
        scan.unverified.len()
    )))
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
        emit_cleanup(self.id, lease.generation, failure.as_ref(), started);
        failure
    }

    fn compose_cleanup(&self, lease: &Lease, case_started: Instant) -> Option<MeasurementFailure> {
        // Every step runs even when an earlier one fails, so a failed close
        // still removes the scratch and runtime directories. The close leaves a
        // small trailing slice for the survivor scan and the directory removals,
        // so a close that times out cannot consume the whole remaining budget
        // and push the rest of cleanup past the case budget.
        let remaining = self.cleanup_remaining_at(case_started);
        let close = self.close_session(lease, remaining.saturating_sub(CLEANUP_TAIL));
        // Survivor termination uses the configured grace capped by what is
        // left, so the whole cleanup stays inside the single 30-second
        // allowance even when a survivor ignores TERM.
        let survivors = self
            .inspect_survivors_within(&lease.ownership(), self.cleanup_remaining_at(case_started));
        let scratch = self.remove_case(lease);
        let browser = self.remove_browser(lease);
        let runtime = self.remove_runtime(lease);
        close.or(survivors).or(scratch).or(browser).or(runtime)
    }
}

fn emit_cleanup(
    adapter_id: u64,
    generation: u64,
    failure: Option<&MeasurementFailure>,
    started: Instant,
) {
    CleanupEvent::new(failure).emit(adapter_id, generation, started);
}
