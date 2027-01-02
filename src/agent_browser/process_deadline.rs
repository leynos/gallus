//! Process launch deadlines shared by staged measurement and cleanup close.
//!
//! A measurement stage carries the case's absolute deadline through command
//! encoding and tracing, so a delayed launch cannot start a child after the
//! caller's deadline. A cleanup close carries a relative budget selected when
//! cleanup starts.

use std::time::{Duration, Instant};

/// The largest budget a run will attempt to represent.
///
/// `Instant + Duration` panics when the sum is outside the platform's range, so
/// a caller-supplied budget (up to `Duration::MAX`) is capped first. No runner
/// needs more than a day, and every real budget is far shorter.
const MAX_RUN_BUDGET: Duration = Duration::from_hours(24);

/// A process launch deadline.
#[derive(Debug, Clone, Copy)]
pub(crate) enum Deadline {
    /// A budget measured from the runner's own launch instant.
    After(Duration),
    /// A fixed monotonic instant computed before command encoding and spans.
    At(Instant),
}

impl Deadline {
    /// Creates a budget measured from launch.
    pub(crate) const fn after(budget: Duration) -> Self { Self::After(budget) }

    /// Creates an absolute deadline that survives launch delays.
    pub(crate) const fn at(deadline: Instant) -> Self { Self::At(deadline) }

    /// Returns the remaining time at `now` without capping it.
    pub(crate) fn remaining_at(self, now: Instant) -> Duration {
        match self {
            Self::After(budget) => budget,
            Self::At(deadline) => deadline.saturating_duration_since(now),
        }
    }

    /// Resolves the launch to an absolute deadline and granted budget.
    pub(super) fn resolve(self, started: Instant) -> (Instant, Duration) {
        let remaining = self.remaining_at(started);
        let granted = remaining.min(MAX_RUN_BUDGET);
        started
            .checked_add(granted)
            .map_or((started, Duration::ZERO), |deadline| (deadline, granted))
    }
}
