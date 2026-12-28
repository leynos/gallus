//! Cleanup orchestration for one case's close, survivors, and directories.
//!
//! The scan that decides what is owned, and the signals that terminate it,
//! live in [`super::ownership`]. This module orders the cleanup steps, keeps
//! every step running even when an earlier one fails, and reports the first
//! failure.

use std::{
    panic::{AssertUnwindSafe, catch_unwind},
    time::{Duration, Instant},
};

use super::{
    AgentBrowserAdapter,
    cleanup_deadline::{RetryAllowance, VerificationAllowance},
    close::CloseRequest,
    lease::Lease,
    ownership::{CaseOwnership, OwnershipScan, SCAN_DEADLINE_ERROR},
    trace::CleanupEvent,
};
use crate::case::{CancellationToken, MeasurementFailure};

/// The slice of the remaining budget kept back from `close` for the survivor
/// scan and the directory removals that follow it.
const CLEANUP_TAIL: Duration = Duration::from_millis(500);
/// The most graceful close may take after a cancellation request, so the
/// survivor scan and directory removals keep their allowance.
const CANCELLED_CLOSE_GRACE: Duration = Duration::from_secs(1);

/// The result of one cleanup pass, retaining whether process ownership was
/// verified independently of whether every cleanup operation succeeded.
pub(super) struct CleanupReport {
    /// The first cleanup failure, or `None` when every step succeeded.
    pub(super) failure: Option<MeasurementFailure>,
    /// Whether the survivor scan verified that no owned processes remain.
    pub(super) is_ownership_verified: bool,
}

/// The inputs and policy for one lease's cleanup pass.
pub(super) struct CleanupInputs<'a> {
    /// The lease whose session and directories are being released.
    pub(super) lease: &'a Lease,
    /// The monotonic instant when the caller's whole-case budget began.
    pub(super) case_started: Instant,
    /// The optional per-invocation cancellation token.
    pub(super) cancellation: Option<&'a CancellationToken>,
    /// Whether a measurement batch launched and may have created a session.
    pub(super) should_close: bool,
}

/// The survivor inspection outcome: failures are reported independently of
/// whether the rescan verified that no owned or unverified process remains.
struct SurvivorInspection {
    failure: Option<MeasurementFailure>,
    is_ownership_verified: bool,
}

impl SurvivorInspection {
    const fn unverified(failure: Option<MeasurementFailure>) -> Self {
        Self {
            failure,
            is_ownership_verified: false,
        }
    }

    const fn verified(failure: Option<MeasurementFailure>) -> Self {
        Self {
            failure,
            is_ownership_verified: true,
        }
    }
}

impl AgentBrowserAdapter {
    fn inspect_survivors_within(
        &self,
        ownership: &CaseOwnership,
        generation: u64,
        verification: &mut VerificationAllowance,
    ) -> SurvivorInspection {
        // The scan itself is bounded by the current deadline: a `/proc` walk can
        // outlast the budget under load, and a truncated walk is a failure, not
        // a clean result, so an unvisited process is never assumed absent. A
        // first scan that crosses the original deadline receives one retry
        // under a fresh bounded allowance before cleanup gives up, so an owned
        // survivor is still found and terminated rather than left unverified.
        let (scan, initial_deadline) =
            match self.initial_survivor_scan(ownership, generation, verification) {
                Ok(result) => result,
                Err(failure) => return SurvivorInspection::unverified(Some(failure)),
            };
        // Verified-owned processes are terminated first, whatever else the
        // scan found, so a labelled stranger cannot strand the real workload.
        // The grace is the configured survivor grace capped by what is left of
        // the budget, never the whole remainder: `terminate` sleeps the grace,
        // so passing the remainder would let a TERM-ignoring survivor consume
        // the case budget before KILL and the removals even run.
        let remaining = initial_deadline.map_or(Duration::MAX, |limit| {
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
            return SurvivorInspection::unverified(termination.or(Some(failure)));
        }
        if !had_owned {
            return SurvivorInspection::verified(termination);
        }
        // Ownership is verified by the rescan alone: a termination error is
        // reported, but a clean rescan proves no owned process remains and
        // releases process-wide admission. A termination that crosses the case
        // deadline starts the one fresh allowance here, once.
        let rescan_deadline = verification.deadline_at(self.support.clock.now());
        let rescan = self.remaining_survivors(ownership, generation, rescan_deadline);
        let is_ownership_verified = rescan.is_none();
        SurvivorInspection {
            failure: termination.or(rescan),
            is_ownership_verified,
        }
    }

    fn initial_survivor_scan(
        &self,
        ownership: &CaseOwnership,
        generation: u64,
        verification: &mut VerificationAllowance,
    ) -> Result<(OwnershipScan, Option<Instant>), MeasurementFailure> {
        let deadline = verification.deadline_at(self.support.clock.now());
        match self.scan_survivors_before(ownership, generation, deadline) {
            Ok(scan) => Ok((scan, deadline)),
            Err(failure) if is_deadline_truncated(&failure) => {
                let RetryAllowance::Deadline(retry_deadline) =
                    verification.start_fresh_after_truncation(self.support.clock.now())
                else {
                    return Err(failure);
                };
                self.scan_survivors_before(ownership, generation, retry_deadline)
                    .map(|scan| (scan, retry_deadline))
            }
            Err(failure) => Err(failure),
        }
    }

    fn scan_survivors_before(
        &self,
        ownership: &CaseOwnership,
        generation: u64,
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
                    generation,
                    category = "survivor_scan",
                    "cannot inspect owned processes"
                );
                MeasurementFailure::Cleanup(format!("cannot inspect owned processes: {error}"))
            })
    }

    fn remaining_survivors(
        &self,
        ownership: &CaseOwnership,
        generation: u64,
        deadline: Option<Instant>,
    ) -> Option<MeasurementFailure> {
        match self.scan_survivors_before(ownership, generation, deadline) {
            Ok(scan) => survivor_state(&scan, self.id, generation),
            Err(failure) => Some(failure),
        }
    }
}

fn survivor_state(
    scan: &OwnershipScan,
    adapter_id: u64,
    generation: u64,
) -> Option<MeasurementFailure> {
    if let Some(failure) = unverified_failure(scan) {
        return Some(failure);
    }
    if scan.owned.is_empty() {
        return None;
    }
    tracing::warn!(
        adapter_id,
        generation,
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

/// Reports whether a scan stopped because its bounded walk reached the deadline.
fn is_deadline_truncated(failure: &MeasurementFailure) -> bool {
    matches!(failure, MeasurementFailure::Cleanup(detail) if detail.contains(SCAN_DEADLINE_ERROR))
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

    pub(super) fn cleanup_at(&self, inputs: &CleanupInputs<'_>) -> CleanupReport {
        let started = self.support.clock.now();
        let span = tracing::info_span!(
            "agent_browser.cleanup",
            adapter_id = self.id,
            generation = inputs.lease.generation
        );
        let _cleanup_span = span.enter();
        let report = self.compose_cleanup(inputs);
        let elapsed = self.support.clock.now().saturating_duration_since(started);
        // A telemetry callback cannot undo the already completed survivor scan.
        drop(catch_unwind(AssertUnwindSafe(|| {
            emit_cleanup(
                self.id,
                inputs.lease.generation,
                report.failure.as_ref(),
                elapsed,
            );
        })));
        report
    }

    fn compose_cleanup(&self, inputs: &CleanupInputs<'_>) -> CleanupReport {
        // Every step runs even when an earlier one fails, so a failed close
        // still removes the scratch and runtime directories. The close is given
        // a budget with a small trailing slice reserved for the survivor scan
        // and the directory removals, so its wait leaves that slice available;
        // synchronous termination commands can still overrun it.
        //
        // The survivor scan and its `kill` are bounded by the whole-case
        // deadline while it has not passed. Cleanup always runs, even after a
        // cancellation or caller-deadline return, so once the deadline has
        // passed verification gets one fresh bounded allowance rather than
        // skipping: a live or unverified tree must still be detected and the
        // slot quarantined. A termination crossing the deadline starts that one
        // allowance for the required rescan, never renewing one already started.
        // The recursive directory removals run unconditionally so scratch state
        // is not leaked; they have no interruptible form and can start after or
        // overrun the deadline (the accepted residual in issue #25).
        let deadline = inputs.case_started.checked_add(self.config.case_budget);
        let remaining = self.cleanup_remaining_at(inputs.case_started);
        let remaining_close = remaining.saturating_sub(CLEANUP_TAIL);
        let close = if inputs.should_close {
            let request = close_request(remaining_close, inputs.cancellation);
            self.close_session(inputs.lease, &request)
        } else {
            // No measurement batch launched, so no session exists to close and
            // cleanup must not spawn a child after the launch budget expired.
            None
        };
        let mut verification = VerificationAllowance::new(deadline, self.config.cleanup_budget);
        let SurvivorInspection {
            failure: survivors,
            is_ownership_verified,
        } = self.inspect_survivors_within(
            &inputs.lease.ownership(),
            inputs.lease.generation,
            &mut verification,
        );
        let scratch = self.remove_case(inputs.lease);
        let browser = self.remove_browser(inputs.lease);
        let runtime = self.remove_runtime(inputs.lease);
        CleanupReport {
            failure: close.or(survivors).or(scratch).or(browser).or(runtime),
            is_ownership_verified,
        }
    }
}

/// Selects the graceful close request from one observation of cancellation.
///
/// A cancellation already set when cleanup starts caps the close and drops the
/// token, so that earlier request cannot interrupt the bounded close attempt.
/// The request is marked cancellation-capped so reaching that deadline is not
/// recorded as a close failure; the survivor scan then decides whether the
/// tree was terminated. Otherwise the live token is forwarded so a later
/// cancellation still stops the close promptly. Reading the state once prevents
/// the budget and token from disagreeing when cancellation lands between
/// separate checks.
fn close_request(
    remaining_close: Duration,
    cancellation: Option<&CancellationToken>,
) -> CloseRequest {
    if cancellation.is_some_and(CancellationToken::is_cancelled) {
        CloseRequest {
            budget: remaining_close.min(CANCELLED_CLOSE_GRACE),
            cancellation: None,
            is_cancellation_capped: true,
        }
    } else {
        CloseRequest {
            budget: remaining_close,
            cancellation: cancellation.cloned(),
            is_cancellation_capped: false,
        }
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

#[cfg(test)]
#[path = "cleanup_tests.rs"]
mod tests;
