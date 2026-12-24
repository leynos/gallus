//! Waiting for outstanding Python pool case supervisors.
//!
//! Closing or dropping the pool waits for every native supervisor so cleanup
//! finishes before the owned scratch root can be removed. The wait retains
//! each completed outcome and reports any cleanup whose ownership was not
//! verified, instead of discarding the result.

use gallus_core::agent_browser::CaseRun;

use crate::clock::Clock;

/// Waits for every outstanding case supervisor, logging its bounded count and
/// elapsed wait. Records each first unverified cleanup detail through
/// `record_unverified` before emitting warning telemetry, and returns that
/// detail so the caller can report it after the wait.
pub(crate) fn wait_for_runs(
    runs: &[CaseRun],
    operation: &'static str,
    clock: &dyn Clock,
    mut record_unverified: impl FnMut(String),
) -> Option<String> {
    let outstanding = runs.len();
    let started = clock.now();
    tracing::debug!(
        operation,
        outstanding_runs = outstanding,
        "waiting for outstanding browser cases"
    );
    let mut unverified = None;
    for run in runs {
        let outcome = run.wait_completed();
        if run.has_unverified_cleanup() {
            let detail = outcome.cleanup.map_or_else(
                || "browser cleanup was not verified".to_owned(),
                |failure| failure.to_string(),
            );
            // Retain the failure before emitting telemetry so a panicking
            // subscriber cannot discard the unverified cleanup record.
            if unverified.is_none() {
                record_unverified(detail.clone());
                unverified = Some(detail.clone());
            }
            tracing::warn!(
                operation,
                cleanup = %detail,
                "browser case cleanup was not verified"
            );
        }
    }
    let elapsed_ms = u64::try_from(clock.now().saturating_duration_since(started).as_millis())
        .unwrap_or(u64::MAX);
    if outstanding > 0 {
        tracing::info!(
            operation,
            outstanding_runs = outstanding,
            elapsed_ms,
            has_unverified_cleanup = unverified.is_some(),
            "finished waiting for outstanding browser cases"
        );
    } else {
        tracing::debug!(
            operation,
            outstanding_runs = outstanding,
            elapsed_ms,
            "finished waiting for outstanding browser cases"
        );
    }
    unverified
}
