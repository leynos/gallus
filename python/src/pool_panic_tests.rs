//! One-shot panic regression for pool closure ownership.
//!
//! The scenario installs a process-wide tracing subscriber and withholds
//! process-wide admission, so it runs in an isolated child test process. A
//! real stand-in CLI leaves a labelled stranger that cleanup cannot prove
//! owned; the subscriber then panics once on the quarantine telemetry event.
//! Closing the pool must keep admission withheld, report the original
//! unverified cleanup record, and retain the owned scratch root.

use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

use gallus_core::{
    agent_browser::CaseRun,
    case::{CancellationToken, MeasurementFailure},
};
use pyo3::Python;
use tempfile::TempDir;
use tracing::subscriber::set_global_default;

use super::{
    panic_support::{
        PanicOnceSubscriber,
        case_request,
        contender_adapter,
        panic_pool,
        registered_run,
        run_isolated_child,
    },
    stranger_guard::StrangerGuard,
};

const QUARANTINE_TARGET: &str = "browser adapter entered quarantine";

/// Runs the one-shot panic scenario in an isolated child process.
fn one_shot_panic_scenario() {
    Python::initialize();
    let root = TempDir::new().expect("the temporary root should exist");
    let (mut pool, environment, scratch_path, handoff) = panic_pool(&root, false);
    let mut stranger = StrangerGuard::new(handoff);
    let panicked = Arc::new(AtomicBool::new(false));
    set_global_default(PanicOnceSubscriber::new(
        Arc::clone(&panicked),
        QUARANTINE_TARGET,
        None,
    ))
    .expect("the isolated child should install its tracing subscriber");

    let run = registered_run(&pool);
    let closed = Python::attach(|py| pool.close(py));
    let outcome = run.wait_completed();

    assert!(
        panicked.load(Ordering::SeqCst),
        "the injected quarantine telemetry panic must have fired once"
    );
    assert!(
        run.has_unverified_cleanup(),
        "the unverified cleanup record must survive the telemetry panic: {outcome:?}"
    );
    assert!(
        outcome
            .cleanup
            .as_ref()
            .is_some_and(|failure| failure.to_string().contains("without verifiable ownership")),
        "the original survivor cleanup failure must be preserved: {outcome:?}"
    );
    let Err(closed) = closed else {
        panic!("closing the pool must report the retained unverified cleanup");
    };
    let message = closed.to_string();
    assert!(
        message.contains("browser cleanup was not verified"),
        "close must report the unverified cleanup: {message}"
    );
    assert!(
        message.contains("without verifiable ownership"),
        "close must preserve the original cleanup failure: {message}"
    );
    assert_eq!(
        environment.remove_calls(),
        0,
        "close must not remove the owned scratch root after an unverified panic"
    );
    assert!(
        scratch_path.exists(),
        "the owned scratch root must be retained on disk: {}",
        scratch_path.display()
    );
    assert!(
        stranger.retain_verified(),
        "the stranger pidfd must verify before the guard releases it"
    );
    let contender = CaseRun::start(
        contender_adapter(&root),
        case_request(),
        CancellationToken::new(),
    );
    let blocked = contender.wait_completed();
    assert!(
        matches!(blocked.failure, Some(MeasurementFailure::Busy)),
        "process-wide admission must remain withheld after the panic: {blocked:?}"
    );
}

/// Runs the one-shot panic scenario in a fresh process so its global subscriber
/// and withheld admission are isolated from other pool tests.
#[test]
fn a_telemetry_panic_after_unverified_cleanup_preserves_pool_ownership() {
    run_isolated_child("pool::panic_tests::one_shot_panic_isolated_child");
}

/// The ignored child scenario for the isolated pool panic regression.
#[test]
#[ignore = "isolated child scenario for \
            a_telemetry_panic_after_unverified_cleanup_preserves_pool_ownership"]
fn one_shot_panic_isolated_child() { one_shot_panic_scenario(); }
