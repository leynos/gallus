//! Cancellable waiting and exception mapping for the Python pool.
//!
//! One case runs on the native supervisor thread owned by [`CaseRun`]. The
//! interpreter thread polls for a pending signal while releasing the GIL; on a
//! signal it requests cancellation, returns `RunCancelled` with the latest
//! validated partial report, and does not join the supervisor. Cleanup
//! continues in native code and the pool's close path waits for it before
//! removing an owned scratch root.

use std::{
    sync::Arc,
    thread,
    time::{Duration, Instant},
};

use gallus_core::{
    agent_browser::{AgentBrowserAdapter, CaseRun, render_case_result},
    case::{
        CancellationToken,
        CaseResult as NativeResult,
        OwnedCaseRequest,
        Scenario as NativeScenario,
        Viewport as NativeViewport,
    },
    contract::Contract as NativeContract,
};
use pyo3::prelude::*;

use crate::{CaseResult, RunCancelled, clock::Clock};

/// The interval between pending-signal polls while a case is outstanding.
const POLL_INTERVAL: Duration = Duration::from_millis(25);

/// The `Send` inputs of one case, moved onto the native supervisor.
pub(crate) struct CheckRequest {
    pub(crate) adapter: Arc<AgentBrowserAdapter>,
    pub(crate) scenario: NativeScenario,
    pub(crate) contract: NativeContract,
    pub(crate) viewport: NativeViewport,
}

impl CheckRequest {
    /// Starts the supervised native case for these inputs.
    ///
    /// `started` is the caller's pre-dispatch budget start, shared with the
    /// supervisor so dispatch and registration time count against the same
    /// deadline.
    pub(crate) fn start(self, started: Instant) -> CaseRun {
        // Cloning the adapter shares its slot, admission and quarantine state,
        // so the supervisor keeps the same ownership the pool exposes.
        let owned = OwnedCaseRequest::new(self.contract, self.scenario, self.viewport);
        CaseRun::start_at(
            (*self.adapter).clone(),
            owned,
            CancellationToken::new(),
            started,
        )
    }
}

/// Either a completed case or the pending signal of a cancelled one.
pub(crate) enum CheckOutcome {
    Finished(NativeResult),
    Interrupted {
        signal: PyErr,
        report: Option<NativeResult>,
    },
}

/// Waits for one supervised case while polling for a pending Python signal.
///
/// The supervisor owns the browser tree, admission and cleanup for the whole
/// case. The caller's `started` instant is captured before dispatch, so
/// dispatch and registration time count against the whole-case budget. On a
/// signal this returns immediately with the latest validated partial report
/// after requesting cancellation; cleanup continues in native code and the
/// pool's close path waits for it. If the whole-case deadline passes first,
/// the actual elapsed wait is recorded and the best available result is
/// returned while the supervisor retains ownership until cleanup is verified.
pub(crate) fn wait_for_case(
    py: Python<'_>,
    run: &CaseRun,
    started: Instant,
    clock: &dyn Clock,
) -> CheckOutcome {
    let budget = run.case_budget();
    loop {
        if let Err(signal) = py.check_signals() {
            return interrupted_outcome(run, started, clock, signal);
        }
        if run.is_finished() {
            return CheckOutcome::Finished(render_case_result(run, &run.wait_completed()));
        }
        let elapsed = clock.now().saturating_duration_since(started);
        if elapsed >= budget {
            return expired_outcome(run, elapsed);
        }
        let slice = budget.saturating_sub(elapsed).min(POLL_INTERVAL);
        // Releasing the GIL lets other Python threads run (including a
        // concurrent `check` that must be rejected as busy) while the native
        // supervisor proceeds.
        py.detach(|| thread::sleep(slice));
    }
}

/// Cancels the supervised run and reports the pending signal with its report.
fn interrupted_outcome(
    run: &CaseRun,
    started: Instant,
    clock: &dyn Clock,
    signal: PyErr,
) -> CheckOutcome {
    let adapter_id = run.adapter_id();
    let generation = run.generation().unwrap_or(0);
    let elapsed_ms = duration_millis(clock.now().saturating_duration_since(started));
    let cancelled_at = clock.now();
    run.cancel();
    run.observer().cancellation_requested();
    let report = run
        .cancellation_outcome()
        .map(|outcome| render_case_result(run, &outcome));
    let cancellation_return_ms =
        duration_millis(clock.now().saturating_duration_since(cancelled_at));
    tracing::info!(
        adapter_id,
        generation,
        category = "cancelled",
        elapsed_ms,
        cancellation_return_ms,
        "python width check interrupted; returning RunCancelled"
    );
    CheckOutcome::Interrupted { signal, report }
}

/// Reports the caller wait expiry with the best available result while the
/// supervisor retains ownership until cleanup verifies.
fn expired_outcome(run: &CaseRun, elapsed: Duration) -> CheckOutcome {
    let wait = run.expire_wait(elapsed);
    if let Some(expired_after) = wait.expired_after() {
        run.observer().pending_expiry(expired_after);
    }
    CheckOutcome::Finished(render_case_result(run, wait.outcome()))
}

/// Converts a duration to whole milliseconds for bounded event fields.
fn duration_millis(duration: Duration) -> u64 {
    u64::try_from(duration.as_millis()).unwrap_or(u64::MAX)
}

/// Builds the exported error for a cancelled case, keeping any partial report.
///
/// `wait_for_case` only reaches this path when `check_signals` reported a
/// pending signal, so a keyboard interrupt is surfaced as the module's
/// `RunCancelled` type, which carries the partial report. Any other exception
/// (a `SystemExit`, or a handler that raised something else) is returned
/// unchanged so its type and message are preserved.
pub(crate) fn interrupted(py: Python<'_>, signal: PyErr, report: Option<NativeResult>) -> PyErr {
    // Only a keyboard interrupt is the cancellation this module promises to
    // report; any other pending exception is the caller's to see, not ours to
    // replace.
    let is_keyboard_interrupt = signal.is_instance_of::<pyo3::exceptions::PyKeyboardInterrupt>(py);
    let error = if is_keyboard_interrupt {
        RunCancelled::new_err("the width check was interrupted")
    } else {
        signal
    };
    let Some(report) = report else {
        return error;
    };
    if let Ok(report) = Py::new(py, CaseResult { inner: report }) {
        drop(error.value(py).setattr("report", report));
    }
    error
}
