//! Regressions for child ownership when teardown cannot confirm its reap.
//!
//! A failing reap wait must keep the unreaped [`Child`] inside the teardown
//! failure and hand it to the deferred reaper on drop, so the direct child is
//! still reaped instead of being abandoned as a zombie. A refused reaper start
//! and a failed deferred wait must retain the handle through the injected
//! retention seam without falling back to an unbounded synchronous wait, with
//! the refused-start fallback capped by the remaining deadline. A retained
//! child that exits later must be reaped by the retention worker without
//! another retention event.

use std::{
    process::{Child, Command, Stdio},
    sync::{Arc, Mutex, PoisonError},
    thread,
    time::{Duration, Instant},
};

use cap_std::{ambient_authority, fs::Dir};
use tempfile::TempDir;

use super::{
    super::trace::{Clock, SystemClock},
    REAP_GRACE,
    ReapHooks,
    Teardown,
};

/// Children handed to the test retention seam, keyed by process id so tests
/// running in parallel in one test process stay isolated.
static RETAINED: Mutex<Vec<(u32, Child)>> = Mutex::new(Vec::new());

/// Bounded wait grants made by the refused-spawn seam, keyed by process id.
static FALLBACK_GRANTS: Mutex<Vec<(u32, Duration)>> = Mutex::new(Vec::new());

/// Reports whether `/proc/<pid>` exists, so a zombie differs from a reaped
/// child.
fn proc_entry_exists(pid: u32) -> bool {
    Dir::open_ambient_dir(format!("/proc/{pid}"), ambient_authority()).is_ok()
}

/// Retains the spawned child in a slot until the scenario takes it, so an
/// assertion failure still has the teardown failure or slot to clean up.
#[expect(
    clippy::zombie_processes,
    reason = "the child is handed to terminate and then the deferred reaper; the slot is only a \
              fallback for a panicking assertion"
)]
fn spawn_child_with(root: &TempDir, sleep: &str) -> (Arc<Mutex<Option<Child>>>, u32) {
    let pid_file = root.path().join("child.pid");
    let script = format!(
        "printf '%s' \"$$\" > '{}'; exec sleep {sleep}",
        pid_file.to_string_lossy().replace('\'', "'\\''")
    );
    let child = Command::new("/bin/sh")
        .args(["-c", &script])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .expect("the child should start");
    let deadline = Instant::now() + Duration::from_secs(5);
    let directory = Dir::open_ambient_dir(root.path(), ambient_authority())
        .expect("the scratch root should open");
    loop {
        let published = directory
            .read_to_string("child.pid")
            .ok()
            .and_then(|text| text.trim().parse::<u32>().ok());
        if let Some(pid) = published {
            return (Arc::new(Mutex::new(Some(child))), pid);
        }
        assert!(
            Instant::now() < deadline,
            "the child never published its pid at {}",
            pid_file.display()
        );
        thread::sleep(Duration::from_millis(20));
    }
}

/// Spawns a child that sleeps for thirty seconds, for teardown scenarios.
fn sleeping_child(root: &TempDir) -> (Arc<Mutex<Option<Child>>>, u32) {
    spawn_child_with(root, "30")
}

/// Spawns a child that exits after half a second, for retention retry tests.
fn exiting_child(root: &TempDir) -> (Arc<Mutex<Option<Child>>>, u32) {
    spawn_child_with(root, "0.5")
}

/// Takes the child out of its guard slot for a teardown call.
fn take_child(slot: &Arc<Mutex<Option<Child>>>) -> Child {
    slot.lock()
        .ok()
        .and_then(|mut guard| guard.take())
        .expect("the spawned child should still be retained in the test slot")
}

/// A reap wait that always fails, simulating an unconfirmed reap.
fn failing_reap_wait(_child: &mut Child, _grace: Duration) -> Result<bool, String> {
    Err("injected reap wait failure".to_owned())
}

/// A reap wait that reports the grace expired, simulating an unreaped child.
///
/// A non-empty grace is rejected so the stub participates in the fallible
/// signature without suppressing the `unnecessary_wraps` diagnostic.
fn expired_reap_wait(_child: &mut Child, grace: Duration) -> Result<bool, String> {
    if grace.is_zero() {
        Err("the reap grace must be non-zero".to_owned())
    } else {
        Ok(std::hint::black_box(false))
    }
}

/// A reaper start that is always refused.
fn refused_spawn(_work: Box<dyn FnOnce() + Send + 'static>) -> std::io::Result<()> {
    Err(std::io::Error::other("injected reaper start failure"))
}

/// A bounded wait for the refused-spawn path that records each grace per
/// process id and reports the grace expired, as an unkillable child would.
fn recording_expired_reap_wait(child: &mut Child, grace: Duration) -> Result<bool, String> {
    if grace > REAP_GRACE {
        Err("the reap grace must not exceed one reap grace".to_owned())
    } else {
        FALLBACK_GRANTS
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push((child.id(), grace));
        Ok(std::hint::black_box(false))
    }
}

/// Takes the bounded wait grants recorded for one process id.
fn take_fallback_grants(pid: u32) -> Vec<Duration> {
    let mut grants = FALLBACK_GRANTS
        .lock()
        .unwrap_or_else(PoisonError::into_inner);
    let selected = grants
        .iter()
        .filter(|(entry, _)| *entry == pid)
        .map(|(_, grace)| *grace)
        .collect();
    grants.retain(|(entry, _)| *entry != pid);
    selected
}

/// A deferred wait that always fails.
fn failing_deferred_wait(_child: &mut Child) -> Result<(), String> {
    Err("injected deferred wait failure".to_owned())
}

/// Records a retained handle so the test can assert and clean it up.
fn recording_retain(child: Child) {
    let pid = child.id();
    RETAINED
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .push((pid, child));
}

/// Takes the retained handle for one process id, if the seam received it.
fn take_retained(pid: u32) -> Option<Child> {
    let mut retained = RETAINED.lock().unwrap_or_else(PoisonError::into_inner);
    let index = retained.iter().position(|(entry, _)| *entry == pid)?;
    Some(retained.remove(index).1)
}

/// Asserts the retention seam received the direct child, then waits on the
/// retained handle so the test leaves no zombie behind.
fn assert_retained_and_reap(pid: u32) {
    let deadline = Instant::now() + Duration::from_secs(3);
    let mut retained = loop {
        if let Some(child) = take_retained(pid) {
            break child;
        }
        assert!(
            Instant::now() < deadline,
            "the retention seam must receive the direct child: pid {pid}"
        );
        thread::sleep(Duration::from_millis(20));
    };
    drop(retained.kill());
    drop(retained.wait());
    assert!(
        !proc_entry_exists(pid),
        "the test must reap its retained child: pid {pid}"
    );
}

/// Production hooks with the injected overrides applied.
fn hooks_with(
    wait: super::ReapWait,
    spawn: super::ReapSpawn,
    deferred: super::DeferredWait,
    retain: super::RetainChild,
) -> ReapHooks {
    ReapHooks {
        wait,
        spawn,
        deferred,
        kill: super::kill_child,
        retain,
    }
}

/// Waits for the child to disappear from `/proc`, meaning it was reaped.
fn wait_until_reaped(pid: u32) -> bool {
    let deadline = Instant::now() + Duration::from_secs(3);
    while Instant::now() < deadline {
        if !proc_entry_exists(pid) {
            return true;
        }
        thread::sleep(Duration::from_millis(20));
    }
    false
}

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

/// A refused reaper start must use one bounded wait and retain the handle
/// instead of falling back to an unbounded synchronous wait.
#[test]
fn a_refused_reaper_start_waits_one_bounded_grace_and_retains_the_child() {
    let root = TempDir::new().expect("the scratch root should exist");
    let (slot, pid) = sleeping_child(&root);
    let clock = SystemClock;
    let teardown = Teardown::new(
        clock.now() + Duration::from_secs(5),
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
        vec![REAP_GRACE, REAP_GRACE],
        "the initial wait and refused-spawn fallback must each be capped at one reap grace"
    );
    assert_retained_and_reap(pid);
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
    assert_retained_and_reap(pid);
}

/// A retained child that exits later must be reaped by the retention worker
/// without another retention or failure event.
#[test]
fn a_retained_child_that_exits_later_is_reaped_without_another_failure() {
    let root = TempDir::new().expect("the scratch root should exist");
    let (slot, pid) = exiting_child(&root);
    super::retain_unreaped_child(take_child(&slot));
    assert!(
        wait_until_reaped(pid),
        "the retention worker must reap a child that exits later: pid {pid}"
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
    assert_retained_and_reap(pid);
}
