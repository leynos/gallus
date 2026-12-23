//! Regression test for draining an adapter during an unwinding scope.
//!
//! A bounded case can return while its supervisor still owns cleanup. Holding
//! the shutdown guard must make an assertion unwind wait for that cleanup, and
//! the gated close below proves the wait until the cleanup gate is released.

use std::{
    panic::{AssertUnwindSafe, catch_unwind, resume_unwind},
    sync::{Arc, mpsc},
    time::Duration,
};

use tempfile::TempDir;

use super::cancel_support::{CLOSE, Gate, GatedRunner, gated_adapter, owned_request, short_config};
use crate::{
    agent_browser::{
        CaseRun,
        admission::OpenAdmission,
        process::ProcessRunner,
        width_driver::fake::{FakeRunner, Mode},
    },
    case::{CancellationToken, CaseStatus},
};

/// A gated close proves the shutdown guard waits through an unwind until
/// cleanup is released, then lets the supervisor finish and remove its state.
#[test]
fn drain_guard_waits_for_gated_cleanup_during_unwind() {
    let root = TempDir::new().expect("the scratch root should exist");
    let inner = FakeRunner::new(Mode::WellFormed(super::well_formed()));
    let (gate, reached, release) = Gate::new(CLOSE);
    let runner: Arc<dyn ProcessRunner> = Arc::new(GatedRunner {
        inner: Arc::clone(&inner),
        gate,
    });
    let adapter = gated_adapter(runner, Arc::new(OpenAdmission), short_config(&root));
    let run = CaseRun::start(adapter.clone(), owned_request(), CancellationToken::new());
    reached
        .recv_timeout(Duration::from_secs(5))
        .expect("the close stage must be reached");
    let (entered_tx, entered_rx) = mpsc::channel();
    let (done_tx, done_rx) = mpsc::channel();
    let guard_adapter = adapter.clone();
    let worker = std::thread::spawn(move || {
        let outcome = catch_unwind(AssertUnwindSafe(|| {
            let _guard = guard_adapter.drain_guard();
            entered_tx
                .send(())
                .expect("the guard entry signal should be received");
            resume_unwind(Box::new("injected assertion unwind"));
        }));
        assert!(
            outcome.is_err(),
            "the injected unwind must be caught after the guard drops"
        );
        done_tx
            .send(())
            .expect("the guard completion signal should be received");
    });
    entered_rx
        .recv_timeout(Duration::from_secs(5))
        .expect("the worker must enter the guarded unwind scope");
    assert!(
        matches!(
            done_rx.recv_timeout(Duration::from_millis(100)),
            Err(mpsc::RecvTimeoutError::Timeout)
        ),
        "the shutdown guard must wait while cleanup is still gated"
    );
    release.send(()).expect("the close gate should release");
    done_rx
        .recv_timeout(Duration::from_secs(5))
        .expect("the shutdown guard must finish once cleanup verifies");
    worker.join().expect("the worker should finish");
    let finished = run.wait_completed_result();
    assert_eq!(
        finished.status(),
        CaseStatus::Passed,
        "verified cleanup must preserve the passing measurement: {finished:?}"
    );
    assert!(
        super::fake::is_empty(root.path()),
        "the drained supervisor must remove its scratch directory"
    );
}
