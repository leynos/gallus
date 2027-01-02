//! Supervisor thread spawning and spawn-failure reporting for [`CaseRun`].
//!
//! Keeping the spawn path separate keeps the run handle's query and wait API
//! readable and lets a failed thread start record bounded telemetry and a
//! terminal outcome without holding admission or blocking `drain`.

use std::{
    panic::{AssertUnwindSafe, catch_unwind},
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU64},
    },
    thread,
};

use tracing::Span;

use super::{CaseRun, RunShared, RunState, supervisor};
use crate::{
    agent_browser::{AgentBrowserAdapter, rows, trace::record_spawn_failure},
    case::{CancellationToken, MeasurementFailure, MeasurementOutcome, OwnedCaseRequest},
};

pub(super) fn start(
    adapter: AgentBrowserAdapter,
    request: OwnedCaseRequest,
    cancellation: CancellationToken,
    started: std::time::Instant,
) -> CaseRun {
    let adapter_id = adapter.id;
    let shared = Arc::new(RunShared {
        request,
        adapter_id,
        generation: AtomicU64::new(0),
        has_lease: AtomicBool::new(false),
        is_ownership_verified: AtomicBool::new(false),
        state: std::sync::Mutex::new(RunState::default()),
        completion: std::sync::Condvar::new(),
        cancellation,
        case_budget: adapter.config.case_budget,
        started,
        clock: Arc::clone(&adapter.support.clock),
    });
    let run = CaseRun {
        shared: Arc::clone(&shared),
    };
    let supervisor_run = run.clone();
    let metrics_adapter = adapter.clone();
    // The registration is owned by the spawned closure, so a panic or a
    // failed thread spawn still decrements the outstanding count and lets
    // `drain` return.
    let registration = adapter.register_supervisor();
    // The supervisor runs on a new thread, which does not inherit tracing
    // context, so capture the caller's current span to keep its events
    // attributable to the case's caller.
    let caller_span = Span::current();
    let spawned = thread::Builder::new()
        .name("gallus-width-case".to_owned())
        .spawn(move || {
            // Measurement panics are handled inside `supervise` so the
            // lease is still cleaned up; this outer guard covers entering
            // the inherited span and everything before outcome publication,
            // so a subscriber panic cannot leave `wait_completed` blocked.
            let supervised = catch_unwind(AssertUnwindSafe(|| {
                let _span = caller_span.enter();
                supervisor::supervise(&adapter, &supervisor_run)
            }));
            let (outcome, is_ownership_verified) = match supervised {
                Ok(result) => result,
                Err(payload) => {
                    supervisor_panic_outcome(&adapter, &supervisor_run, payload.as_ref())
                }
            };
            supervisor_run.finish(outcome, is_ownership_verified);
            drop(registration);
        });
    if let Err(error) = spawned {
        // The guard moved into the closure and is dropped with the failed
        // spawn attempt, so a failed start cannot hold `drain` open.
        let outcome = rows::failure_outcome(MeasurementFailure::Transport(format!(
            "cannot start the case supervisor: {error}"
        )));
        record_spawn_failure(adapter_id);
        metrics_adapter.record_outcome_metrics(&outcome, started);
        run.finish(outcome, true);
    }
    run
}

/// Builds the terminal outcome for a supervisor panic, preserving a completed
/// cleanup record or the unverified ownership of a panicked lease.
fn supervisor_panic_outcome(
    adapter: &AgentBrowserAdapter,
    run: &CaseRun,
    payload: &(dyn std::any::Any + Send),
) -> (MeasurementOutcome, bool) {
    let (pending_outcome, is_ownership_verified) = match run.pending_outcome() {
        Some((pending, verified)) => (pending, verified),
        None => (
            rows::failure_outcome(MeasurementFailure::Transport(format!(
                "the case supervisor panicked: {}",
                supervisor::panic_message(payload)
            ))),
            // A panic before lease acquisition owns no process tree to verify;
            // after lease acquisition only a published verified cleanup lets
            // admission be released, otherwise it stays withheld so the pool
            // retains the scratch root.
            !run.has_lease_ownership() || run.is_ownership_verified(),
        ),
    };
    let outcome = if pending_outcome.cleanup.is_none() && !is_ownership_verified {
        MeasurementOutcome {
            cleanup: Some(MeasurementFailure::Cleanup(
                "the case supervisor panicked before cleanup could be verified".to_owned(),
            )),
            ..pending_outcome
        }
    } else {
        pending_outcome
    };
    if outcome.cleanup.is_some() && !is_ownership_verified {
        let detail = outcome.cleanup.as_ref().map_or_else(
            || "the case supervisor panicked".to_owned(),
            ToString::to_string,
        );
        adapter.quarantine_panicked_case(detail);
    }
    let started = run.started();
    drop(catch_unwind(AssertUnwindSafe(|| {
        adapter.record_outcome_metrics(&outcome, started);
    })));
    (outcome, is_ownership_verified)
}
