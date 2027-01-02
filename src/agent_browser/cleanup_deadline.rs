//! Bounded survivor-scan deadlines across initial verification and rescan.
//!
//! Cleanup grants one fresh bounded allowance when the whole-case deadline has
//! passed before verification starts. A synchronous termination can cross the
//! deadline after the initial scan; the required post-termination rescan then
//! receives that fresh allowance, while an allowance already started is reused
//! exactly and never renewed.

use std::time::{Duration, Instant};

/// The fresh allowance state: not started, or the exact selected deadline
/// (which is `None` when the timeout cannot be represented).
#[derive(Clone, Copy, Debug)]
enum FreshAllowance {
    NotStarted,
    Started(Option<Instant>),
}

/// The result of requesting a fresh retry allowance after a truncated scan.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum RetryAllowance {
    /// No fresh allowance can start because one already started or no case
    /// deadline exists.
    Unavailable,
    /// The retry is bounded by this deadline (`None` when unrepresentable).
    Deadline(Option<Instant>),
}

/// Schedules the bounded deadlines for the initial survivor scan and the
/// post-termination rescan.
#[derive(Clone, Copy, Debug)]
pub(super) struct VerificationAllowance {
    deadline: Option<Instant>,
    allowance: Duration,
    fresh: FreshAllowance,
}

impl VerificationAllowance {
    /// Starts with the original whole-case deadline and configured allowance.
    pub(super) const fn new(deadline: Option<Instant>, allowance: Duration) -> Self {
        Self {
            deadline,
            allowance,
            fresh: FreshAllowance::NotStarted,
        }
    }

    /// Returns the deadline for a survivor scan observed at `now`.
    ///
    /// While the original case deadline is live it bounds the scan. Once it has
    /// passed, the first scan after that selects one fresh allowance; any later
    /// scan reuses that exact deadline even if it has expired.
    pub(super) fn deadline_at(&mut self, now: Instant) -> Option<Instant> {
        if let FreshAllowance::Started(limit) = self.fresh {
            return limit;
        }
        match self.deadline {
            Some(limit) if now < limit => Some(limit),
            Some(_) => self.start_fresh(now),
            None => None,
        }
    }

    /// Starts the one fresh allowance after a scan truncated by the original
    /// case deadline, reporting whether the retry is available.
    ///
    /// A deadline-truncated initial scan gets one retry under this allowance;
    /// a scan that already used a fresh allowance never starts another.
    pub(super) fn start_fresh_after_truncation(&mut self, now: Instant) -> RetryAllowance {
        if let FreshAllowance::Started(_) = self.fresh {
            return RetryAllowance::Unavailable;
        }
        match self.deadline {
            Some(limit) if now < limit => RetryAllowance::Unavailable,
            Some(_) => RetryAllowance::Deadline(self.start_fresh(now)),
            None => RetryAllowance::Unavailable,
        }
    }

    fn start_fresh(&mut self, now: Instant) -> Option<Instant> {
        let limit = now.checked_add(self.allowance);
        self.fresh = FreshAllowance::Started(limit);
        limit
    }
}
