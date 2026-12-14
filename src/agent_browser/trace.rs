//! Bounded tracing helpers shared by the adapter lifecycle and cleanup.
//!
//! Fields are deliberately limited to stable categories and elapsed time so
//! events cannot carry command text, page content or free-form error detail.

use std::time::Instant;

use crate::case::{MeasurementFailure, MeasurementOutcome};

/// A narrow monotonic clock so tests can control durations and deadlines.
pub(crate) trait Clock: Send + Sync {
    fn now(&self) -> Instant;
}

/// The production clock.
pub(crate) struct SystemClock;

impl Clock for SystemClock {
    fn now(&self) -> Instant { Instant::now() }
}

pub(super) fn elapsed_millis(started: Instant) -> u64 {
    u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX)
}

pub(super) fn elapsed_millis_f64(started: Instant) -> f64 {
    f64::from(u32::try_from(elapsed_millis(started)).unwrap_or(u32::MAX))
}

pub(super) const fn outcome_category(outcome: &MeasurementOutcome) -> &'static str {
    match (&outcome.failure, &outcome.cleanup, &outcome.measurement) {
        (Some(failure), ..) => failure_category(failure),
        (None, Some(cleanup), _) => failure_category(cleanup),
        (None, None, Some(_)) => "measured",
        (None, None, None) => "unknown",
    }
}

pub(super) const fn failure_category(failure: &MeasurementFailure) -> &'static str {
    match failure {
        MeasurementFailure::Busy => "busy",
        MeasurementFailure::Quarantined(_) => "quarantined",
        MeasurementFailure::Unavailable(_) => "unavailable",
        MeasurementFailure::Transport(_) => "transport",
        MeasurementFailure::Timeout { .. } => "timeout",
        MeasurementFailure::Protocol(_) => "protocol",
        MeasurementFailure::Readiness(_) => "readiness",
        MeasurementFailure::Cleanup(_) => "cleanup",
        MeasurementFailure::Unstable(_) => "unstable",
        MeasurementFailure::Capability(_) => "capability",
        MeasurementFailure::FractionalWidth { .. } => "fractional_width",
    }
}
