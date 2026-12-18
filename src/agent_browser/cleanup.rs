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
    trace::{duration_millis, duration_millis_f64, failure_category},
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
    fn emit(self, adapter_id: u64, generation: u64, elapsed: Duration) {
        metrics::histogram!(
            "gallus.browser.cleanup.duration_ms",
            "phase" => "cleanup",
            "category" => self.category
        )
        .record(duration_millis_f64(elapsed));
        if self.failed {
            tracing::warn!(
                adapter_id,
                generation,
                phase = "cleanup",
                outcome = "failed",
                category = self.category,
                elapsed_ms = duration_millis(elapsed),
                "browser cleanup finished"
            );
        } else {
            tracing::debug!(
                adapter_id,
                generation,
                phase = "cleanup",
                outcome = "completed",
                category = self.category,
                elapsed_ms = duration_millis(elapsed),
                "browser cleanup finished"
            );
        }
    }
}

impl AgentBrowserAdapter {
    fn inspect_survivors_within(
        &self,
        ownership: &CaseOwnership,
        deadline: Option<Instant>,
    ) -> Option<MeasurementFailure> {
        // The scan itself is bounded by `deadline`: a `/proc` walk can outlast
        // the budget under load, and a truncated walk is a failure, not a clean
        // result, so an unvisited process is never assumed absent.
        let scan = match self.scan_survivors_before(ownership, deadline) {
            Ok(scan) => scan,
            Err(failure) => return Some(failure),
        };
        // Verified-owned processes are terminated first, whatever else the
        // scan found, so a labelled stranger cannot strand the real workload.
        // The grace is the configured survivor grace capped by what is left of
        // the budget, never the whole remainder: `terminate` sleeps the grace,
        // so passing the remainder would let a TERM-ignoring survivor consume
        // the case budget before KILL and the removals even run.
        let remaining = deadline.map_or(Duration::MAX, |limit| {
            limit.saturating_duration_since(self.support.clock.now())
        });
        let had_owned = !scan.owned.is_empty();
        let termination = if had_owned {
            self.support
                .processes
                .terminate(&scan.owned, self.config.survivor_grace.min(remaining))
                .err()
                .map(|error| {
                    MeasurementFailure::Cleanup(format!(
                        "cannot terminate owned processes: {error}"
                    ))
                })
        } else {
            None
        };
        // Unverified processes are never signalled — a label in an argument is
        // not authority to kill — so their presence outranks any survivor the
        // rescan reports and quarantines the slot instead.
        if let Some(failure) = unverified_failure(&scan) {
            return termination.or(Some(failure));
        }
        let survivors = had_owned
            .then(|| self.remaining_survivors(ownership, deadline))
            .flatten();
        termination.or(survivors)
    }

    fn scan_survivors_before(
        &self,
        ownership: &CaseOwnership,
        deadline: Option<Instant>,
    ) -> Result<OwnershipScan, MeasurementFailure> {
        self.support
            .processes
            .scan_before(ownership, deadline, self.support.clock.as_ref())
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

    fn remaining_survivors(
        &self,
        ownership: &CaseOwnership,
        deadline: Option<Instant>,
    ) -> Option<MeasurementFailure> {
        match self.scan_survivors_before(ownership, deadline) {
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
        let elapsed = self
            .support
            .clock
            .now()
            .saturating_duration_since(case_started);
        self.config.case_budget.saturating_sub(elapsed)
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
        let elapsed = self.support.clock.now().saturating_duration_since(started);
        emit_cleanup(self.id, lease.generation, failure.as_ref(), elapsed);
        failure
    }

    fn compose_cleanup(&self, lease: &Lease, case_started: Instant) -> Option<MeasurementFailure> {
        // Every step runs even when an earlier one fails, so a failed close
        // still removes the scratch and runtime directories. The close is given
        // a budget with a small trailing slice reserved for the survivor scan
        // and the directory removals, so its wait leaves that slice available;
        // synchronous termination commands can still overrun it.
        //
        // The survivor scan and its `kill` are additionally gated by one
        // absolute deadline: once the whole-case budget is spent, the scan is
        // not started, because its `/proc` walk and signals have no other bound.
        // The recursive directory removals run unconditionally so scratch state
        // is not leaked; they have no interruptible form and can start after or
        // overrun the deadline (the accepted residual in issue #25).
        let deadline = case_started.checked_add(self.config.case_budget);
        let remaining = self.cleanup_remaining_at(case_started);
        let close = self.close_session(lease, remaining.saturating_sub(CLEANUP_TAIL));
        let survivors = self.within(deadline, || {
            self.inspect_survivors_within(&lease.ownership(), deadline)
        });
        let scratch = self.remove_case(lease);
        let browser = self.remove_browser(lease);
        let runtime = self.remove_runtime(lease);
        close.or(survivors).or(scratch).or(browser).or(runtime)
    }

    /// Runs the survivor scan only while the whole-case deadline has not passed.
    ///
    /// The scan walks `/proc` and may signal survivors, neither of which has
    /// another bound; once the budget is spent it is not started and reports a
    /// bounded cleanup failure instead. Skips appear as a quarantine-worthy
    /// failure rather than a clean result, so an unbounded scan is never
    /// silently assumed to have found nothing.
    fn within(
        &self,
        deadline: Option<Instant>,
        step: impl FnOnce() -> Option<MeasurementFailure>,
    ) -> Option<MeasurementFailure> {
        if deadline.is_some_and(|limit| self.support.clock.now() >= limit) {
            return Some(MeasurementFailure::Cleanup(
                "the survivor scan was skipped at the whole-case deadline".to_owned(),
            ));
        }
        step()
    }
}

fn emit_cleanup(
    adapter_id: u64,
    generation: u64,
    failure: Option<&MeasurementFailure>,
    elapsed: Duration,
) {
    CleanupEvent::new(failure).emit(adapter_id, generation, elapsed);
}
