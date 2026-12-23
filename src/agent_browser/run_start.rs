//! Supervisor thread spawning and spawn-failure reporting for [`CaseRun`].
//!
//! Keeping the spawn path separate keeps the run handle's query and wait API
//! readable and lets a failed thread start record bounded telemetry and a
//! terminal outcome without holding admission or blocking `drain`.

use std::{
    sync::{Arc, atomic::AtomicU64},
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
) -> CaseRun {
    let adapter_id = adapter.id;
    let shared = Arc::new(RunShared {
        request,
        adapter_id,
        generation: AtomicU64::new(0),
        state: std::sync::Mutex::new(RunState::default()),
        completion: std::sync::Condvar::new(),
        cancellation,
        case_budget: adapter.config.case_budget,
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
            let _span = caller_span.enter();
            // Measurement panics are handled inside `supervise` so the
            // lease is still cleaned up; this outer guard only keeps a
            // terminal outcome for an unexpected panic elsewhere.
            let (outcome, is_ownership_verified) =
                std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    supervisor::supervise(&adapter, &supervisor_run)
                }))
                .unwrap_or_else(|_| (supervisor_panic_outcome(&adapter), false));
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
        let started = metrics_adapter.support.clock.now();
        metrics_adapter.record_outcome_metrics(&outcome, started);
        run.finish(outcome, true);
    }
    run
}

/// Builds and records the terminal outcome for a supervisor panic.
fn supervisor_panic_outcome(adapter: &AgentBrowserAdapter) -> MeasurementOutcome {
    let outcome = rows::failure_outcome(MeasurementFailure::Transport(
        "the case supervisor panicked".to_owned(),
    ));
    let started = adapter.support.clock.now();
    adapter.record_outcome_metrics(&outcome, started);
    outcome
}
