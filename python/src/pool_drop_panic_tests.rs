//! One-shot panic regression for pool drop telemetry handoff.
//!
//! `BrowserViewPool::drop` drains runs before waiting. The wait-for-runs debug
//! event can panic from a tracing subscriber before any supervisor is awaited.
//! The drop path must still wait for every drained supervisor before the panic
//! unwinds, leaving no supervisor without a waiter.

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

/// Asserts the drop thread is waiting on gated cleanup after a telemetry panic.
fn assert_drop_waits_after_panic(
    run: &CaseRun,
    panicked: &AtomicBool,
    done_rx: &mpsc::Receiver<()>,
) {
    assert!(
        panicked.load(Ordering::SeqCst),
        "the drop wait telemetry panic must have fired once"
    );
    assert!(
        matches!(
            done_rx.recv_timeout(Duration::from_millis(100)),
            Err(mpsc::RecvTimeoutError::Timeout)
        ),
        "drop must wait for cleanup even after its telemetry panics"
    );
    assert!(
        !run.is_finished(),
        "the supervisor must stay pending until its cleanup gate releases"
    );
}

/// A telemetry panic during drop must not unwind before cleanup finishes.
fn drop_telemetry_panic_scenario() {
    Python::initialize();
    let root = TempDir::new().expect("the temporary root should exist");
    let (pool, environment, scratch_path, handoff) = panic_pool(&root, true);
    let mut stranger = StrangerGuard::new(handoff.clone());
    let panicked = Arc::new(AtomicBool::new(false));
    let (panic_tx, panic_rx) = mpsc::channel();
    set_global_default(
        PanicOnceSubscriber::new(Arc::clone(&panicked), WAIT_TARGET, None)
            .with_panic_signal(panic_tx),
    )
    .expect("the isolated child should install its tracing subscriber");

    let run = registered_run(&pool);
    let (done_tx, done_rx) = mpsc::channel();
    let drop_result = std::thread::scope(|scope| {
        let dropper = scope.spawn(move || {
            let result = catch_unwind(AssertUnwindSafe(move || drop(pool)));
            let _ = done_tx.send(()).ok();
            result
        });
        assert!(
            wait_for_file(&handoff.join("close-waiting")),
            "the gated stand-in must reach its pending close"
        );
        panic_rx
            .recv_timeout(Duration::from_secs(5))
            .expect("the drop wait telemetry panic must fire within the bound");
        assert_drop_waits_after_panic(&run, &panicked, &done_rx);
        write_release_close(&handoff);
        dropper.join().expect("the dropping thread should finish")
    });
    assert!(
        drop_result.is_err(),
        "drop must still propagate the telemetry panic after waiting"
    );
    assert!(
        run.is_finished(),
        "drop must have awaited the supervisor before unwinding"
    );
    let outcome = run.wait_completed();
    assert!(
        run.has_unverified_cleanup(),
        "the awaited supervisor must report its unverified cleanup: {outcome:?}"
    );
    assert_eq!(
        environment.remove_calls(),
        0,
        "drop must retain the scratch root after unverified cleanup"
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

/// Runs the drop telemetry panic scenario in an isolated child process.
#[test]
fn a_drop_telemetry_panic_still_waits_for_every_supervisor() {
    run_isolated_child("pool::drop_panic_tests::drop_telemetry_panic_isolated_child");
}

/// The ignored child scenario for the drop telemetry panic regression.
#[test]
#[ignore = "isolated child scenario for a_drop_telemetry_panic_still_waits_for_every_supervisor"]
fn drop_telemetry_panic_isolated_child() { drop_telemetry_panic_scenario(); }
