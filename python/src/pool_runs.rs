//! Waiting for outstanding Python pool case supervisors.
//!
//! Closing or dropping the pool waits for every native supervisor so cleanup
//! finishes before the owned scratch root can be removed. The wait retains
//! each completed outcome and reports any cleanup whose ownership was not
//! verified, instead of discarding the result. A drop cannot be retried after
//! unwinding, so its wait captures telemetry panics until every drained
//! supervisor has completed; a close keeps its run handles in state instead
//! and propagates a telemetry panic immediately so a retry can resume waiting.

use std::{
    any::Any,
    panic::{AssertUnwindSafe, catch_unwind, resume_unwind},
};

use gallus_core::agent_browser::CaseRun;

use crate::clock::Clock;

type PanicPayload = Box<dyn Any + Send>;

/// How telemetry panics are propagated during a run wait.
#[derive(Clone, Copy)]
enum TelemetryPanicPolicy {
    /// Propagate immediately; the caller retains run handles for a retry.
    Propagate,
    /// Capture the first panic and resume after every run is awaited.
    DeferUntilWaited,
}

/// Emits one telemetry event under the configured panic policy.
fn emit_telemetry(
    panic_payload: &mut Option<PanicPayload>,
    policy: TelemetryPanicPolicy,
    emit: impl FnOnce(),
) {
    if let Err(payload) = catch_unwind(AssertUnwindSafe(emit)) {
        match policy {
            TelemetryPanicPolicy::Propagate => resume_unwind(payload),
            TelemetryPanicPolicy::DeferUntilWaited => {
                if panic_payload.is_none() {
                    *panic_payload = Some(payload);
                }
            }
        }
    }
}

/// Waits for every outstanding case supervisor, logging its bounded count and
/// elapsed wait. Records each first unverified cleanup detail through
/// `record_unverified` before emitting warning telemetry, and returns that
/// detail so the caller can report it after the wait.
pub(crate) fn wait_for_runs(
    runs: &[CaseRun],
    operation: &'static str,
    clock: &dyn Clock,
    record_unverified: impl FnMut(String),
) -> Option<String> {
    wait_for_runs_with(
        runs,
        RunWait {
            operation,
            clock,
            policy: TelemetryPanicPolicy::Propagate,
        },
        record_unverified,
    )
}

/// Waits for every supervisor drained by `Drop`, finishing every wait even when
/// telemetry panics so no supervisor is left without a waiter.
pub(crate) fn wait_for_dropped_runs(
    runs: &[CaseRun],
    operation: &'static str,
    clock: &dyn Clock,
) -> Option<String> {
    wait_for_runs_with(
        runs,
        RunWait {
            operation,
            clock,
            policy: TelemetryPanicPolicy::DeferUntilWaited,
        },
        |_| {},
    )
}

/// The operation, clock and telemetry policy governing one run wait.
#[derive(Clone, Copy)]
struct RunWait<'a> {
    operation: &'static str,
    clock: &'a dyn Clock,
    policy: TelemetryPanicPolicy,
}

fn wait_for_runs_with(
    runs: &[CaseRun],
    wait: RunWait<'_>,
    mut record_unverified: impl FnMut(String),
) -> Option<String> {
    let RunWait {
        operation,
        clock,
        policy,
    } = wait;
    let outstanding = runs.len();
    let started = clock.now();
    let mut panic_payload = None;
    emit_telemetry(&mut panic_payload, policy, || {
        tracing::debug!(
            operation,
            outstanding_runs = outstanding,
            "waiting for outstanding browser cases"
        );
    });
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
            emit_telemetry(&mut panic_payload, policy, || {
                tracing::warn!(
                    operation,
                    category = "unverified_cleanup",
                    "browser case cleanup was not verified"
                );
            });
        }
    }
    let elapsed_ms = u64::try_from(clock.now().saturating_duration_since(started).as_millis())
        .unwrap_or(u64::MAX);
    emit_telemetry(&mut panic_payload, policy, || {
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
    });
    if let Some(payload) = panic_payload {
        resume_unwind(payload);
    }
    unverified
}
