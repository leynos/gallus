//! Regressions for the persistent reaping owner and the deadline-preserving
//! fallback used when no poller can be started.
//!
//! A bounded synchronous fallback without a reaping owner must poll only its
//! granted grace and leave the registry idle, while an exhausted deferred-reap
//! fallback still hands a live child to the process-wide owner so it is reaped
//! after exit without another retention event.

use std::{sync::atomic::Ordering, time::Duration};

use tempfile::TempDir;

use super::{
    super::trace::{Clock, SystemClock},
    RetainWait,
    Teardown,
    support::{
        RETRY_START_ATTEMPTS,
        exiting_child,
        gated_child,
        hooks_for_live_retention,
        open_gate,
        proc_entry_exists,
        proc_is_zombie,
        refused_retry_start,
        retention_guard,
        take_child,
        wait_for_retention_idle,
        wait_until_reaped,
    },
};

#[test]
fn dropping_a_fixture_slot_reaps_its_child() {
    let root = TempDir::new().expect("the scratch root should exist");
    let (slot, pid) = gated_child(&root);
    drop(slot);
    assert!(
        wait_until_reaped(pid),
        "the dropped fixture must reap child {pid}"
    );
}

/// A synchronous retention fallback without a reaping owner must poll only
/// for its granted grace even when the child outlives the teardown deadline,
/// and leave the registry idle for a later retention.
#[test]
fn bounded_retention_without_owner_polls_only_its_grace() {
    let _guard = retention_guard();
    wait_for_retention_idle();
    let root = TempDir::new().expect("the scratch root should exist");
    let (slot, pid) = gated_child(&root);
    let before = RETRY_START_ATTEMPTS.load(Ordering::SeqCst);
    let started = std::time::Instant::now();
    super::retain_unreaped_without_owner(
        take_child(&slot),
        refused_retry_start,
        RetainWait::Bounded(Duration::ZERO),
    );
    assert!(
        started.elapsed() < Duration::from_secs(1),
        "a zero-grace fallback must not wait for the live child: pid {pid}"
    );
    assert!(
        RETRY_START_ATTEMPTS.load(Ordering::SeqCst) >= before + 3,
        "the bounded fallback must exhaust its immediate retry attempts before giving up: pid \
         {pid}"
    );
    {
        let retained = super::UNREAPED
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        assert!(
            !retained.is_retrying,
            "an exhausted no-owner fallback must leave the retry state idle: pid {pid}"
        );
    }
    open_gate(&root);
    let second_root = TempDir::new().expect("the second scratch root should exist");
    let (second_slot, second_pid) = exiting_child(&second_root);
    super::retain_unreaped_with(take_child(&second_slot), super::spawn_retry_worker);
    assert!(
        wait_until_reaped(pid),
        "a later retention worker must reap the child left idle by the fallback: pid {pid}"
    );
    assert!(
        wait_until_reaped(second_pid),
        "the later retention worker must reap its own child: pid {second_pid}"
    );
    wait_for_retention_idle();
}

/// Refusing the initial reaper and every retry-worker start while the child
/// is alive must still hand the child to the process-wide reaping owner, which
/// reaps it after exit without another retention event.
#[test]
fn a_refused_reaper_and_retry_starts_still_reap_a_live_child_after_exit() {
    let _guard = retention_guard();
    wait_for_retention_idle();
    let root = TempDir::new().expect("the scratch root should exist");
    let (slot, pid) = gated_child(&root);
    let before = RETRY_START_ATTEMPTS.load(Ordering::SeqCst);
    let clock = SystemClock;
    let teardown = Teardown::new(
        clock.now() + Duration::from_secs(5),
        &clock,
        hooks_for_live_retention(),
    );
    let started = std::time::Instant::now();
    super::defer_reap_for_test(take_child(&slot), teardown);
    assert!(
        started.elapsed() < Duration::from_secs(1),
        "the refused-reaper fallback must hand the live child to the owner without waiting: pid \
         {pid}"
    );
    assert_eq!(
        RETRY_START_ATTEMPTS.load(Ordering::SeqCst),
        before + 3,
        "the refused reaper fallback must exhaust its worker attempts before handing the child to \
         the reaping owner: pid {pid}"
    );
    assert!(
        proc_entry_exists(pid) && !proc_is_zombie(pid),
        "the child must still be alive while the reaping owner waits: pid {pid}"
    );
    open_gate(&root);
    assert!(
        wait_until_reaped(pid),
        "the process-wide reaping owner must reap the live child after it exits without another \
         retention: pid {pid}"
    );
    wait_for_retention_idle();
}
