//! Bounded tracing helpers shared by the adapter lifecycle and cleanup.
//!
//! Fields are deliberately limited to stable categories and elapsed time so
//! events cannot carry command text, page content or free-form error detail.

use std::time::Instant;

use crate::case::MeasurementFailure;

pub(super) fn elapsed_millis(started: Instant) -> u64 {
    u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX)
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
    }
}
