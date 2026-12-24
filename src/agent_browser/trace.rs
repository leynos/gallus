//! Bounded tracing helpers shared by the adapter lifecycle and cleanup.
//!
//! Fields are deliberately limited to stable categories and elapsed time so
//! events cannot carry command text, page content or free-form error detail.

use std::time::{Duration, Instant};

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

pub(super) fn duration_millis(duration: Duration) -> u64 {
    u64::try_from(duration.as_millis()).unwrap_or(u64::MAX)
}

pub(super) fn duration_millis_f64(duration: Duration) -> f64 {
    f64::from(u32::try_from(duration_millis(duration)).unwrap_or(u32::MAX))
}

pub(super) fn record_pending_expiry(adapter_id: u64, generation: u64, elapsed: Duration) {
    metrics::counter!(
        "gallus.browser.case.pending_expired",
        "category" => "cleanup_pending"
    )
    .increment(1);
    metrics::histogram!("gallus.browser.case.pending_wait_ms").record(duration_millis_f64(elapsed));
    tracing::warn!(
        adapter_id,
        generation,
        category = "cleanup_pending",
        elapsed_ms = duration_millis(elapsed),
        "browser case wait expired while cleanup remained pending"
    );
}

pub(super) fn record_cancellation_request(adapter_id: u64, generation: u64) {
    metrics::counter!("gallus.browser.case.cancellation_requests").increment(1);
    tracing::info!(
        adapter_id,
        generation,
        category = "cancelled",
        "browser case cancellation requested"
    );
}

pub(super) fn record_stage_cancellation(adapter_id: u64, generation: u64, phase: &'static str) {
    tracing::info!(
        adapter_id,
        generation,
        phase,
        category = "cancelled",
        "browser batch observed cancellation before start"
    );
}

pub(super) fn record_spawn_failure(adapter_id: u64) {
    metrics::counter!(
        "gallus.browser.case.start_failures",
        "category" => "spawn"
    )
    .increment(1);
    tracing::error!(
        adapter_id,
        generation = 0,
        category = "spawn",
        "cannot start the case supervisor"
    );
}

/// Bounded telemetry emitted when one cleanup pass finishes.
pub(super) struct CleanupEvent {
    failed: bool,
    category: &'static str,
}

impl CleanupEvent {
    pub(super) fn new(failure: Option<&MeasurementFailure>) -> Self {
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
    pub(super) fn emit(self, adapter_id: u64, generation: u64, elapsed: Duration) {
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
        MeasurementFailure::Cancelled { .. } => "cancelled",
    }
}
