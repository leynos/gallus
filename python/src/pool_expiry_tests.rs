//! Python-boundary budget-expiry regression for `BrowserViewPool::check`.
//!
//! A pool with a short configured budget runs a stand-in CLI that blocks in
//! readiness while an injected clock advances past the whole-case budget. The
//! caller must receive a pending-cleanup result with the leased session
//! evidence, and the pending-expiry warning must be recorded at the Python
//! boundary. The stand-in's close is gated so the native supervisor cannot
//! complete before the pending result is asserted; retained run handles are
//! then cancelled without draining pool state, and `pool.close()` must wait
//! for verified cleanup before returning. The test runs in an isolated child
//! process so its tracing subscriber cannot interfere with other tests.

use std::{
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    time::Duration,
};

use gallus_core::agent_browser::CaseRun;
use pyo3::{Py, Python};
use tracing::subscriber::with_default;

use super::{
    BrowserViewPool,
    Contract as PyContract,
    Scenario as PyScenario,
    Viewport as PyViewport,
    expiry_support::{
        ExpiryFixture,
        ExpirySubscriber,
        expiry_contract,
        expiry_fixture,
        expiry_pool,
        expiry_scenario,
        expiry_viewport,
    },
    lock_state,
    panic_support::{run_isolated_child, write_release_close},
};
use crate::CaseResult;

/// Runs one check against the pool with the expiry tracing subscriber.
fn run_expiry_check(pool: &BrowserViewPool, seen: &Arc<AtomicBool>) -> CaseResult {
    with_default(
        ExpirySubscriber {
            seen: Arc::clone(seen),
        },
        || {
            Python::attach(|py| {
                let py_scenario = Py::new(
                    py,
                    PyScenario {
                        inner: expiry_scenario(),
                    },
                )
                .expect("the Python scenario should allocate");
                let py_contract = Py::new(
                    py,
                    PyContract {
                        inner: expiry_contract(),
                    },
                )
                .expect("the Python contract should allocate");
                let py_viewport = Py::new(
                    py,
                    PyViewport {
                        inner: expiry_viewport(),
                    },
                )
                .expect("the Python viewport should allocate");
                pool.check(
                    py,
                    py_scenario.bind(py).borrow(),
                    py_contract.bind(py).borrow(),
                    py_viewport.bind(py).borrow(),
                )
            })
        },
    )
    .expect("a budget expiry must return a case result")
}

/// Asserts the expired check reports pending cleanup with leased evidence.
fn assert_expiry_result(result: &CaseResult, seen: &AtomicBool) {
    let reason = result.inner.reason();
    let detail = reason.detail().unwrap_or_default().to_owned();
    let evidence = result
        .inner
        .evidence()
        .cloned()
        .expect("a pending result must retain the leased session evidence");
    assert_eq!(
        reason.name(),
        "cleanup",
        "an expired caller wait must return a pending-cleanup result: reason={}, detail={detail}",
        reason.name()
    );
    assert!(
        detail.contains("cleanup is still pending"),
        "the pending-cleanup detail must be explicit: reason={}, detail={detail}",
        reason.name()
    );
    assert!(
        evidence.session.starts_with("gallus-"),
        "the pending result must carry the real session: {evidence:?}"
    );
    assert!(
        seen.load(Ordering::SeqCst),
        "the pending-expiry event must be recorded at the Python boundary"
    );
}

/// Waits for a handoff marker written by the stand-in CLI.
fn wait_for_close_waiting(fixture: &ExpiryFixture) -> bool {
    let deadline = std::time::Instant::now() + Duration::from_secs(15);
    let waiting = fixture.close_waiting();
    while std::time::Instant::now() < deadline {
        if waiting.exists() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    waiting.exists()
}

/// Releases the stand-in's close gate when the scenario exits, even on unwind.
struct CloseGateGuard {
    handoff: std::path::PathBuf,
}

impl CloseGateGuard {
    const fn new(handoff: std::path::PathBuf) -> Self { Self { handoff } }
}

impl Drop for CloseGateGuard {
    fn drop(&mut self) { write_release_close(&self.handoff); }
}

/// Releases the gated close if an assertion unwinds inside the scoped close.
struct ScopedGateRelease<'a> {
    handoff: &'a Path,
}

impl Drop for ScopedGateRelease<'_> {
    fn drop(&mut self) { write_release_close(self.handoff); }
}

/// The outcome of a close call made while the supervisor was gated.
struct GatedClose {
    result: Result<(), pyo3::PyErr>,
}

/// Starts `pool.close()` while the supervisor is gated, proves it waits, then
/// cancels the retained handles and releases the gate.
fn close_while_gated(
    pool: &mut BrowserViewPool,
    fixture: &ExpiryFixture,
    retained: &[CaseRun],
) -> GatedClose {
    let (done_tx, done_rx) = mpsc::channel();
    std::thread::scope(|scope| {
        let close = scope.spawn(|| {
            let result = Python::attach(|py| pool.close(py));
            let _ = done_tx.send(()).ok();
            result
        });
        let _release = ScopedGateRelease {
            handoff: &fixture.handoff,
        };
        assert!(
            wait_for_close_waiting(fixture),
            "the supervisor must reach its gated close while the run is retained"
        );
        assert!(
            retained.iter().all(|run| !run.is_finished()),
            "the gated supervisor must keep every retained run unfinished"
        );
        assert!(
            matches!(
                done_rx.recv_timeout(Duration::from_millis(100)),
                Err(mpsc::RecvTimeoutError::Timeout)
            ),
            "pool.close must wait while the supervisor remains gated"
        );
        for run in retained {
            run.cancel();
        }
        write_release_close(&fixture.handoff);
        GatedClose {
            result: close.join().expect("the close thread should finish"),
        }
    })
}

/// Asserts `close()` returned verified cleanup for the cancelled retained run.
fn assert_verified_close_outcome(closed: &Result<(), pyo3::PyErr>, run: &CaseRun) {
    assert!(
        closed.is_ok(),
        "pool.close must report verified cleanup: {:?}",
        closed.as_ref().err().map(|error| error.to_string())
    );
    let outcome = run.wait_completed();
    assert!(
        run.is_finished() && !run.has_unverified_cleanup(),
        "the cancelled supervisor must finish with verified cleanup: {outcome:?}"
    );
    assert!(
        outcome.cleanup.is_none(),
        "the supervisor must record no cleanup failure: {outcome:?}"
    );
}

/// Runs the budget-expiry scenario in the calling process.
fn budget_expiry_scenario() {
    Python::initialize();
    let fixture = expiry_fixture();
    let mut pool = expiry_pool(&fixture);
    let _gate = CloseGateGuard::new(fixture.handoff.clone());
    let result = run_expiry_check(&pool, &fixture.seen);
    assert_expiry_result(&result, &fixture.seen);
    let retained = lock_state(&pool.state).retained_runs();
    assert_eq!(
        retained.len(),
        1,
        "the pending check must leave one run registered without draining pool state"
    );
    let Some(run) = retained.first() else {
        panic!("the pending check must retain its run handle in pool state");
    };
    assert!(
        !run.is_finished(),
        "the gated supervisor must remain unfinished while the pending result is asserted"
    );
    let closed = close_while_gated(&mut pool, &fixture, &retained);
    assert_verified_close_outcome(&closed.result, run);
}

/// The ignored child scenario for the budget-expiry regression.
#[test]
#[ignore = "isolated child scenario for an_expired_python_check_reports_pending_cleanup"]
fn budget_expiry_isolated_child() { budget_expiry_scenario(); }

/// Runs the budget-expiry scenario in an isolated child process for subscriber
/// isolation.
#[test]
fn an_expired_python_check_reports_pending_cleanup() {
    run_isolated_child("pool::expiry_tests::budget_expiry_isolated_child");
}
