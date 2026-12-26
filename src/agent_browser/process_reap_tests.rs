//! Regressions for child ownership when teardown cannot confirm its reap.
//!
//! A failing reap wait must keep the unreaped [`Child`] inside the teardown
//! failure and hand it to the deferred reaper on drop, so the direct child is
//! still reaped instead of being abandoned as a zombie.

use std::{
    process::{Child, Command, Stdio},
    sync::Arc,
    thread,
    time::{Duration, Instant},
};

use cap_std::{ambient_authority, fs::Dir};
use tempfile::TempDir;

use super::{
    super::trace::{Clock, SystemClock},
    Teardown,
};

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
fn sleeping_child(root: &TempDir) -> (Arc<std::sync::Mutex<Option<Child>>>, u32) {
    let pid_file = root.path().join("child.pid");
    let script = format!(
        "printf '%s' \"$$\" > '{}'; exec sleep 30",
        pid_file.to_string_lossy().replace('\'', "'\\''")
    );
    let child = Command::new("/bin/sh")
        .args(["-c", &script])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .expect("the sleeping child should start");
    let deadline = Instant::now() + Duration::from_secs(5);
    let directory = Dir::open_ambient_dir(root.path(), ambient_authority())
        .expect("the scratch root should open");
    loop {
        let published = directory
            .read_to_string("child.pid")
            .ok()
            .and_then(|text| text.trim().parse::<u32>().ok());
        if let Some(pid) = published {
            return (Arc::new(std::sync::Mutex::new(Some(child))), pid);
        }
        assert!(
            Instant::now() < deadline,
            "the child never published its pid at {}",
            pid_file.display()
        );
        thread::sleep(Duration::from_millis(20));
    }
}

/// Takes the child out of its guard slot for a teardown call.
fn take_child(slot: &Arc<std::sync::Mutex<Option<Child>>>) -> Child {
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

#[test]
fn a_failed_reap_retains_child_ownership_and_defers_the_reap() {
    let root = TempDir::new().expect("the scratch root should exist");
    let (slot, pid) = sleeping_child(&root);
    let clock = SystemClock;
    let teardown = Teardown::new(
        clock.now() + Duration::from_secs(5),
        &clock,
        failing_reap_wait,
    );
    let failure = super::terminate(take_child(&slot), teardown)
        .expect_err("an injected reap failure must be reported as teardown failure");
    assert!(
        failure.detail().contains("injected reap wait failure"),
        "teardown must retain the reap failure detail: {}",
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

/// The deferred reaper must also reap a child left unreaped because the grace
/// expired (`Ok(false)`), not only when the wait returned an error.
#[test]
fn a_grace_expiry_retains_child_ownership_for_the_deferred_reaper() {
    let root = TempDir::new().expect("the scratch root should exist");
    let (slot, pid) = sleeping_child(&root);
    let clock = SystemClock;
    let teardown = Teardown::new(
        clock.now() + Duration::from_secs(5),
        &clock,
        expired_reap_wait,
    );
    let failure = super::terminate(take_child(&slot), teardown)
        .expect_err("an expired reap grace must be reported as teardown failure");
    assert!(
        failure.detail().contains("not reaped within its grace"),
        "teardown must report the expired reap grace: {}",
        failure.detail()
    );
    drop(failure);
    assert!(
        wait_until_reaped(pid),
        "the expired grace must still reap through the deferred reaper: pid {pid}"
    );
}
