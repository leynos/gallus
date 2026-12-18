//! Cancellable worker execution and exception mapping for the Python pool.
//!
//! The native case runs on a scoped worker while the interpreter thread polls
//! for a pending signal and releases the GIL around each poll. Keeping that
//! protocol separate from the `BrowserViewPool` resource scope makes the
//! threading and exception rules explicit.

use std::{
    sync::Arc,
    thread::{self, ScopedJoinHandle},
    time::Duration,
};

use gallus_core::{
    agent_browser::AgentBrowserAdapter,
    case::{
        CaseRequest,
        CaseResult as NativeResult,
        Scenario as NativeScenario,
        Viewport as NativeViewport,
        check,
    },
    contract::Contract as NativeContract,
};
use pyo3::prelude::*;

use crate::{CaseResult, RunCancelled};

/// The interval between pending-signal polls while a case is outstanding.
const POLL_INTERVAL: Duration = Duration::from_millis(25);

/// The `Send` inputs of one case, moved onto the worker thread.
pub(crate) struct CheckRequest {
    pub(crate) adapter: Arc<AgentBrowserAdapter>,
    pub(crate) scenario: NativeScenario,
    pub(crate) contract: NativeContract,
    pub(crate) viewport: NativeViewport,
}

impl CheckRequest {
    fn run(self) -> NativeResult {
        let request = CaseRequest {
            contract: &self.contract,
            scenario: &self.scenario,
            viewport: self.viewport,
        };
        check(self.adapter.as_ref(), &request)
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

/// Runs a case on a worker thread while polling for a pending interrupt.
///
/// Python only observes a signal when it executes bytecode, so the poll happens
/// here rather than inside the detached case. The worker owns only `Send`
/// values: [`Python`] is `!Send` and stays on this thread, which holds the GIL
/// except during the bounded release that lets the worker proceed.
pub(crate) fn run_cancellable(py: Python<'_>, request: CheckRequest) -> CheckOutcome {
    thread::scope(|scope| {
        let worker = scope.spawn(move || request.run());
        poll_for_interrupt(py, worker)
    })
}

fn poll_for_interrupt(py: Python<'_>, worker: ScopedJoinHandle<'_, NativeResult>) -> CheckOutcome {
    loop {
        // The signal check needs the GIL on the interpreter thread; the sleep
        // releases it so other Python threads (including a concurrent `check`
        // that must be rejected as busy) run while the native worker proceeds.
        if let Err(signal) = py.check_signals() {
            return interrupted_outcome(py, signal, worker);
        }
        if worker.is_finished() {
            return CheckOutcome::Finished(join_for_result(worker));
        }
        py.detach(|| thread::sleep(POLL_INTERVAL));
    }
}

fn interrupted_outcome(
    py: Python<'_>,
    signal: PyErr,
    worker: ScopedJoinHandle<'_, NativeResult>,
) -> CheckOutcome {
    // An interrupt cannot stop native work already in flight. Returning early
    // would hand the slot back while its browser tree might still be live, so
    // the wait here is deliberate: the case owns a best-effort 30-second budget
    // with a 5-second cleanup reserve, its cleanup only releases the slot after
    // a verified scan, and synchronous termination or recursive directory
    // removal can start after or overrun the deadline (the accepted residual in
    // issue #25). The pending signal is preserved across the wait; the join
    // releases the GIL so other Python threads are not blocked for the budget.
    let report = py.detach(|| join_for_result(worker));
    CheckOutcome::Interrupted {
        signal,
        report: Some(report),
    }
}

fn join_for_result(worker: ScopedJoinHandle<'_, NativeResult>) -> NativeResult {
    match worker.join() {
        Ok(result) => result,
        Err(panic) => std::panic::resume_unwind(panic),
    }
}

/// Builds the exported error for a cancelled case, keeping any partial report.
///
/// `poll_for_interrupt` only reaches this path when `check_signals` reported a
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
