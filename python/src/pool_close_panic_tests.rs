//! One-shot panic regressions for pool close telemetry handoff.
//!
//! The wait-for-runs debug event and the unverified-cleanup warning are emitted
//! during `BrowserViewPool::close`. These scenarios panic once at each boundary
//! in isolated child processes, catch the unwind, and retry `close()` to prove
//! the pending run handle and unverified cleanup record were preserved.

use std::{
    panic::{AssertUnwindSafe, catch_unwind},
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    time::{Duration, Instant},
};

use gallus_core::agent_browser::CaseRun;
use pyo3::Python;
use tempfile::TempDir;
use tracing::subscriber::set_global_default;

use super::{
    BrowserViewPool,
    panic_support::{
        PanicOnceSubscriber,
        panic_pool,
        registered_run,
        run_isolated_child,
        write_release_close,
    },
    stranger_guard::StrangerGuard,
};

const WAIT_TARGET: &str = "waiting for outstanding browser cases";
const WARNING_TARGET: &str = "browser case cleanup was not verified";

/// Waits for a handoff marker written by the stand-in CLI.
fn wait_for_file(path: &Path) -> bool {
    let deadline = Instant::now() + Duration::from_secs(5);
    while Instant::now() < deadline {
        if path.exists() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    path.exists()
}

/// Checks the retry close result, root retention and verified stranger handle.
fn assert_unverified_close_retained(
    result: Result<(), pyo3::PyErr>,
    remove_calls: usize,
    scratch_path: &Path,
    stranger: &mut StrangerGuard,
) {
    let Err(error) = result else {
        panic!("retry close must report the retained unverified cleanup");
    };
    let message = error.to_string();
    assert!(
        message.contains("browser cleanup was not verified"),
        "retry close must report the unverified cleanup: {message}"
    );
    assert!(
        message.contains("without verifiable ownership"),
        "retry close must preserve the original cleanup failure: {message}"
    );
    assert_eq!(
        remove_calls, 0,
        "retry close must retain the owned scratch root after an unverified panic"
    );
    assert!(
        scratch_path.exists(),
        "the owned scratch root must remain on disk: {}",
        scratch_path.display()
    );
    assert!(
        stranger.retain_verified(),
        "the stranger pidfd must verify before the guard releases it"
    );
}

/// Installs a wait-telemetry panic subscriber and returns its signal endpoints.
fn install_wait_panic_subscriber(panicked: &Arc<AtomicBool>) -> mpsc::Receiver<()> {
    let (retry_wait_tx, retry_wait_rx) = mpsc::channel();
    set_global_default(
        PanicOnceSubscriber::new(Arc::clone(panicked), WAIT_TARGET, None)
            .with_wait_signal(retry_wait_tx),
    )
    .expect("the isolated child should install its tracing subscriber");
    retry_wait_rx
}

/// Asserts the first close unwound through the wait telemetry panic while the
/// run stayed pending and its gated close began.
fn assert_first_close_unwound(
    first: Result<Result<(), pyo3::PyErr>, Box<dyn std::any::Any + Send>>,
    panicked: &AtomicBool,
    run: &CaseRun,
    handoff: &Path,
) {
    assert!(
        first.is_err(),
        "the injected wait telemetry panic must unwind the first close"
    );
    assert!(
        panicked.load(Ordering::SeqCst),
        "the wait telemetry panic must have fired once"
    );
    assert!(
        !run.is_finished(),
        "the pending cleanup must stay owned after the first close panics"
    );
    assert!(
        wait_for_file(&handoff.join("close-waiting")),
        "the gated stand-in must reach its pending close"
    );
}

/// Runs the retry close in a thread while proving it waits on the gated cleanup.
fn run_gated_retry(
    pool: &mut BrowserViewPool,
    run: &CaseRun,
    handoff: &Path,
    retry_wait_rx: mpsc::Receiver<()>,
) -> Option<Result<(), pyo3::PyErr>> {
    let (done_tx, done_rx) = mpsc::channel();
    std::thread::scope(|scope| {
        let retry = scope.spawn(|| {
            let result = Python::attach(|py| pool.close(py));
            let _ = done_tx.send(()).ok();
            result
        });
        retry_wait_rx
            .recv_timeout(Duration::from_secs(5))
            .expect("the retry close must reach its pending wait before cleanup is released");
        assert!(
            !run.is_finished(),
            "the supervisor must still be pending when the retry reaches its wait"
        );
        assert!(
            matches!(
                done_rx.recv_timeout(Duration::from_millis(100)),
                Err(mpsc::RecvTimeoutError::Timeout)
            ),
            "the retry close must wait while the supervisor's cleanup is gated"
        );
        write_release_close(handoff);
        Some(retry.join().expect("the retry close thread should finish"))
    })
}

/// A wait telemetry panic must retain the pending run for a retry to await.
fn wait_telemetry_panic_scenario() {
    Python::initialize();
    let root = TempDir::new().expect("the temporary root should exist");
    let (mut pool, environment, scratch_path, handoff) = panic_pool(&root, true);
    let mut stranger = StrangerGuard::new(handoff.clone());
    let panicked = Arc::new(AtomicBool::new(false));
    let retry_wait_rx = install_wait_panic_subscriber(&panicked);

    let run = registered_run(&pool);
    let first = catch_unwind(AssertUnwindSafe(|| Python::attach(|py| pool.close(py))));
    assert_first_close_unwound(first, &panicked, &run, &handoff);
    let second = run_gated_retry(&mut pool, &run, &handoff, retry_wait_rx)
        .expect("the retry close must have run");
    assert_unverified_close_retained(
        second,
        environment.remove_calls(),
        &scratch_path,
        &mut stranger,
    );
    let outcome = run.wait_completed();
    assert!(
        run.has_unverified_cleanup(),
        "retry close must have awaited the unverified cleanup: {outcome:?}"
    );
    assert!(
        outcome
            .cleanup
            .as_ref()
            .is_some_and(|failure| failure.to_string().contains("without verifiable ownership")),
        "the original survivor cleanup failure must be preserved: {outcome:?}"
    );
}

/// An unverified-cleanup warning panic must retain the failure for a retry.
fn warning_panic_scenario() {
    Python::initialize();
    let root = TempDir::new().expect("the temporary root should exist");
    let (mut pool, environment, scratch_path, handoff) = panic_pool(&root, true);
    let mut stranger = StrangerGuard::new(handoff.clone());
    let panicked = Arc::new(AtomicBool::new(false));
    set_global_default(PanicOnceSubscriber::new(
        Arc::clone(&panicked),
        WARNING_TARGET,
        Some(handoff),
    ))
    .expect("the isolated child should install its tracing subscriber");

    let run = registered_run(&pool);
    let first = catch_unwind(AssertUnwindSafe(|| Python::attach(|py| pool.close(py))));
    assert!(
        first.is_err(),
        "the injected unverified warning panic must unwind the first close"
    );
    assert!(
        panicked.load(Ordering::SeqCst),
        "the unverified-cleanup warning panic must have fired once"
    );
    assert!(
        run.is_finished(),
        "the run must complete before its warning telemetry can panic"
    );
    let outcome = run.wait_completed();
    assert!(
        run.has_unverified_cleanup(),
        "the run must carry the unverified cleanup warning: {outcome:?}"
    );
    let second = Python::attach(|py| pool.close(py));
    assert_unverified_close_retained(
        second,
        environment.remove_calls(),
        &scratch_path,
        &mut stranger,
    );
}

/// Runs the wait telemetry panic scenario in an isolated child process.
#[test]
fn a_wait_telemetry_panic_keeps_the_pending_run_for_retry() {
    run_isolated_child("pool::close_panic_tests::wait_telemetry_isolated_child");
}

/// The ignored child scenario for the wait telemetry panic regression.
#[test]
#[ignore = "isolated child scenario for a_wait_telemetry_panic_keeps_the_pending_run_for_retry"]
fn wait_telemetry_isolated_child() { wait_telemetry_panic_scenario(); }

/// Runs the unverified-cleanup warning panic scenario in an isolated child.
#[test]
fn an_unverified_warning_panic_keeps_the_failure_for_retry() {
    run_isolated_child("pool::close_panic_tests::warning_panic_isolated_child");
}

/// The ignored child scenario for the unverified warning panic regression.
#[test]
#[ignore = "isolated child scenario for an_unverified_warning_panic_keeps_the_failure_for_retry"]
fn warning_panic_isolated_child() { warning_panic_scenario(); }
