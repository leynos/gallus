//! Regressions for child ownership when teardown cannot confirm its reap.
//!
//! A failing reap wait keeps the unreaped [`Child`] inside the teardown
//! failure and hands it to the deferred reaper on drop, so the direct child is
//! still reaped instead of being abandoned as a zombie. A refused reaper start
//! and a failed deferred wait retain the handle through the injected retention
//! seam without falling back to an unbounded synchronous wait, with the
//! refused-start fallback capped by the remaining deadline and recomputed at
//! the wait boundary. A retained child that exits later is reaped by the
//! retention worker, which retries an immediate refused start; when every
//! worker start is refused the current detachment keeps polling until the live
//! child exits, so it is reaped without another retention.

use std::{sync::atomic::Ordering, time::Duration};

use tempfile::TempDir;

use super::{
    super::trace::{Clock, SystemClock},
    REAP_GRACE,
    RetainWait,
    Teardown,
    support::{
        FLAKY_RETRY_ATTEMPTS,
        RETRY_START_ATTEMPTS,
        SteppingClock,
        advancing_refused_spawn,
        assert_retained_and_reap,
        exiting_child,
        expired_reap_wait,
        failing_deferred_wait,
        failing_reap_wait,
        flaky_retry_start,
        gated_child,
        hooks_with,
        open_gate,
        proc_entry_exists,
        proc_is_zombie,
        recording_expired_reap_wait,
        recording_retain,
        refused_retry_start,
        refused_spawn,
        retention_guard,
        sleeping_child,
        take_child,
        take_fallback_grants,
        wait_for_retention_idle,
        wait_until_reaped,
        wait_until_zombie,
    },
};

/// Runs one teardown whose reap wait does not confirm the reap and asserts the
/// deferred reaper reaps the child after the failure is dropped.
fn assert_deferred_reaper_reaps(wait: super::ReapWait, expected_detail: &str) {
    let root = TempDir::new().expect("the scratch root should exist");
    let (slot, pid) = sleeping_child(&root);
    let clock = SystemClock;
    let teardown = Teardown::new(
        clock.now() + Duration::from_secs(5),
        &clock,
        hooks_with(
            wait,
            super::spawn_reaper,
            super::wait_for_deferred_reap,
            super::retain_unreaped_child,
        ),
    );
    let failure = super::terminate(take_child(&slot), teardown)
        .expect_err("an unconfirmed reap must be reported as teardown failure");
    assert!(
        failure.detail().contains(expected_detail),
        "teardown must retain the reap failure detail {expected_detail:?}: {}",
        failure.detail()
    );
    assert!(
        proc_entry_exists(pid),
        "the killed child must remain observable before the deferred reaper runs: pid {pid}"
    );
    drop(failure);
    assert!(
        wait_until_reaped(pid),
        "dropping the teardown failure must hand the child to a reaper that reaps it: pid {pid}"
    );
}

#[test]
fn a_failed_reap_retains_child_ownership_and_defers_the_reap() {
    assert_deferred_reaper_reaps(failing_reap_wait, "injected reap wait failure");
}

/// The deferred reaper must also reap a child left unreaped because the grace
/// expired (`Ok(false)`), not only when the wait returned an error.
#[test]
fn a_grace_expiry_retains_child_ownership_for_the_deferred_reaper() {
    assert_deferred_reaper_reaps(expired_reap_wait, "not reaped within its grace");
}

/// Runs one refused-reaper-start teardown and returns its bounded wait grants
/// and process id after confirming the child was retained and reaped.
fn refused_start_grants(
    clock: &dyn Clock,
    deadline: std::time::Instant,
    spawn: super::ReapSpawn,
) -> (u32, Vec<Duration>) {
    let root = TempDir::new().expect("the scratch root should exist");
    let (slot, pid) = sleeping_child(&root);
    let teardown = Teardown::new(
        deadline,
        clock,
        hooks_with(
            recording_expired_reap_wait,
            spawn,
            super::wait_for_deferred_reap,
            recording_retain,
        ),
    );
    let failure = super::terminate(take_child(&slot), teardown)
        .expect_err("an expired reap grace must be reported as teardown failure");
    drop(failure);
    let grants = take_fallback_grants(pid);
    assert_retained_and_reap(pid, RetainWait::Bounded(Duration::ZERO));
    (pid, grants)
}

/// A refused reaper start must use one bounded wait and retain the handle
/// instead of falling back to an unbounded synchronous wait.
#[test]
fn a_refused_reaper_start_waits_one_bounded_grace_and_retains_the_child() {
    let clock = SystemClock;
    let (_, grants) =
        refused_start_grants(&clock, clock.now() + Duration::from_secs(5), refused_spawn);
    assert_eq!(
        grants,
        vec![REAP_GRACE, REAP_GRACE],
        "the initial wait and refused-spawn fallback must each be capped at one reap grace"
    );
}

/// An expired deadline must cap the refused-spawn fallback at zero rather
/// than granting a fresh reap grace past the process deadline.
#[test]
fn a_refused_reaper_start_after_the_deadline_does_not_wait_past_it() {
    let root = TempDir::new().expect("the scratch root should exist");
    let (slot, pid) = sleeping_child(&root);
    let clock = SystemClock;
    let expired = clock
        .now()
        .checked_sub(Duration::from_secs(1))
        .expect("the monotonic clock should have at least one second of history");
    let teardown = Teardown::new(
        expired,
        &clock,
        hooks_with(
            recording_expired_reap_wait,
            refused_spawn,
            super::wait_for_deferred_reap,
            recording_retain,
        ),
    );
    let failure = super::terminate(take_child(&slot), teardown)
        .expect_err("an expired reap grace must be reported as teardown failure");
    drop(failure);
    assert_eq!(
        take_fallback_grants(pid),
        vec![Duration::from_millis(1), Duration::ZERO],
        "an expired deadline must cap the initial wait to its 1 ms floor and the refused-spawn \
         fallback to zero"
    );
    assert_retained_and_reap(pid, RetainWait::Bounded(Duration::ZERO));
}

/// A retained child that exits later must be reaped by the retention worker
/// without another retention or failure event.
#[test]
fn a_retained_child_that_exits_later_is_reaped_without_another_failure() {
    let _guard = retention_guard();
    wait_for_retention_idle();
    let root = TempDir::new().expect("the scratch root should exist");
    let (slot, pid) = exiting_child(&root);
    super::retain_unreaped_child(take_child(&slot), RetainWait::UntilReaped);
    assert!(
        wait_until_reaped(pid),
        "the retention worker must reap a child that exits later: pid {pid}"
    );
}

/// A refused retention-worker start must retry immediately within the same
/// retention call rather than waiting for another failure event.
#[test]
fn a_refused_retry_worker_start_recovers_within_the_same_retention() {
    let _guard = retention_guard();
    wait_for_retention_idle();
    let root = TempDir::new().expect("the scratch root should exist");
    let (slot, pid) = exiting_child(&root);
    let before = FLAKY_RETRY_ATTEMPTS.load(Ordering::SeqCst);
    super::retain_unreaped_with(take_child(&slot), flaky_retry_start);
    assert_eq!(
        FLAKY_RETRY_ATTEMPTS.load(Ordering::SeqCst),
        before + 2,
        "a refused retry-worker start must be retried immediately within the same retention"
    );
    assert!(
        wait_until_reaped(pid),
        "the recovered retention worker must reap a child that exits later: pid {pid}"
    );
}

/// Exhausting the bounded retry-worker attempts must warn without panicking,
/// reap an already-exited retained child synchronously, and leave the next
/// retention free to start a worker again.
#[test]
fn exhausted_retry_worker_starts_leave_the_next_retention_to_retry() {
    let _guard = retention_guard();
    wait_for_retention_idle();
    let first_root = TempDir::new().expect("the first scratch root should exist");
    let (slot, pid) = exiting_child(&first_root);
    assert!(
        wait_until_zombie(pid),
        "the first child must exit before its retention is attempted: pid {pid}"
    );
    let before = RETRY_START_ATTEMPTS.load(Ordering::SeqCst);
    super::retain_unreaped_with(take_child(&slot), refused_retry_start);
    assert_eq!(
        RETRY_START_ATTEMPTS.load(Ordering::SeqCst),
        before + 3,
        "a refused retry-worker start must make the bounded three attempts"
    );
    assert!(
        wait_until_reaped(pid),
        "an exhausted worker start must reap the already-exited retained child: pid {pid}"
    );
    let second_root = TempDir::new().expect("the second scratch root should exist");
    let (second_slot, second_pid) = exiting_child(&second_root);
    super::retain_unreaped_with(take_child(&second_slot), super::spawn_retry_worker);
    assert!(
        wait_until_reaped(second_pid),
        "the next retention must start a worker again: pid {second_pid}"
    );
}

/// Exhausting retry-worker starts while the child is alive must reap it after
/// exit without another retention event, even though no retry thread started.
#[test]
fn exhausted_retry_worker_starts_reap_a_live_child_after_exit() {
    let _guard = retention_guard();
    wait_for_retention_idle();
    let root = TempDir::new().expect("the scratch root should exist");
    let (slot, pid) = gated_child(&root);
    let before = RETRY_START_ATTEMPTS.load(Ordering::SeqCst);
    let retained_handle = std::thread::spawn(move || {
        super::retain_unreaped_with(take_child(&slot), refused_retry_start);
    });
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    while RETRY_START_ATTEMPTS.load(Ordering::SeqCst) < before + 3 {
        assert!(
            std::time::Instant::now() < deadline,
            "all three retry-worker starts must be refused while the child is still alive: pid \
             {pid}"
        );
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(
        proc_entry_exists(pid) && !proc_is_zombie(pid),
        "the child must still be alive while its retention fallback polls: pid {pid}"
    );
    open_gate(&root);
    assert!(
        wait_until_reaped(pid),
        "the retained-child poll must reap the live child after it exits without another \
         retention: pid {pid}"
    );
    assert_eq!(
        RETRY_START_ATTEMPTS.load(Ordering::SeqCst),
        before + 3,
        "a refused retry-worker start must make the bounded three attempts"
    );
    wait_for_retention_idle();
    retained_handle
        .join()
        .expect("the retention caller thread must finish after the child is reaped");
}

/// A synchronous retention fallback must poll only for its granted grace even
/// when the child outlives the teardown deadline.
#[test]
fn bounded_retention_polls_only_its_grace() {
    let _guard = retention_guard();
    wait_for_retention_idle();
    let root = TempDir::new().expect("the scratch root should exist");
    let (slot, pid) = sleeping_child(&root);
    let before = RETRY_START_ATTEMPTS.load(Ordering::SeqCst);
    let started = std::time::Instant::now();
    super::retain_unreaped_bounded(take_child(&slot), refused_retry_start, Duration::ZERO);
    assert!(
        started.elapsed() < Duration::from_secs(1),
        "a zero-grace fallback must not wait for the live child: pid {pid}"
    );
    assert!(
        RETRY_START_ATTEMPTS.load(Ordering::SeqCst) >= before + 3,
        "the bounded fallback must exhaust its immediate retry attempts before giving up: pid \
         {pid}"
    );
    reap_retained_for_test(pid);
}

/// Removes one retained child from the production registry and reaps it so a
/// bounded-fallback regression leaves no zombie behind.
fn reap_retained_for_test(pid: u32) {
    let mut retained = super::UNREAPED
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    assert!(
        !retained.is_retrying,
        "an exhausted bounded fallback must leave the retry state idle for a later retention: pid \
         {pid}"
    );
    let index = retained
        .children
        .iter()
        .position(|entry| entry.id() == pid)
        .expect("the bounded fallback must keep the still-running child retained");
    let mut child = retained.children.remove(index);
    drop(retained);
    drop(child.kill());
    drop(child.wait());
    assert!(
        wait_until_reaped(pid),
        "the test must reap the retained child: pid {pid}"
    );
}

/// A stepping clock proves the fallback recomputes its remaining grace at the
/// wait boundary, so a deadline passing after the first read is honoured.
#[test]
fn a_refused_reaper_start_recomputes_remaining_grace_at_the_wait_boundary() {
    SteppingClock::reset();
    let clock = SteppingClock;
    let (_, grants) = refused_start_grants(
        &clock,
        clock.now() + Duration::from_secs(5),
        advancing_refused_spawn,
    );
    assert_eq!(
        grants,
        vec![Duration::from_secs(2), Duration::ZERO],
        "the wait boundary must recompute the remaining grace after the deadline advances"
    );
}

/// A failed deferred wait must retain the handle instead of reporting a
/// confirmed reap.
#[test]
fn a_failed_deferred_wait_retains_the_child() {
    let root = TempDir::new().expect("the scratch root should exist");
    let (slot, pid) = sleeping_child(&root);
    let clock = SystemClock;
    let teardown = Teardown::new(
        clock.now() + Duration::from_secs(5),
        &clock,
        hooks_with(
            expired_reap_wait,
            super::spawn_reaper,
            failing_deferred_wait,
            recording_retain,
        ),
    );
    let failure = super::terminate(take_child(&slot), teardown)
        .expect_err("an expired reap grace must be reported as teardown failure");
    drop(failure);
    assert_retained_and_reap(pid, RetainWait::UntilReaped);
}
