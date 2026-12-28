//! Process-inspection and child-guard helpers shared by the teardown
//! regressions.
//!
//! Kept in a separate module so the teardown test support stays within the
//! module size limit while every regression uses the same `/proc` checks.

use std::{
    process::Child,
    thread,
    time::{Duration, Instant},
};

use cap_std::{ambient_authority, fs::Dir};

/// Kills and waits for a spawned child when an assertion unwinds before the
/// child is handed to a teardown path.
///
/// Dropping a [`Child`] alone neither terminates nor reaps the process, so a
/// failed fixture assertion would strand it.
pub(super) struct ChildKillGuard(Option<Child>);

impl ChildKillGuard {
    /// Wraps a freshly spawned child in the cleanup guard.
    pub(super) const fn new(child: Child) -> Self { Self(Some(child)) }

    /// Disarms the guard and returns the child for handoff.
    pub(super) fn take(&mut self) -> Child {
        self.0
            .take()
            .expect("the guarded child should still be owned")
    }
}

impl Drop for ChildKillGuard {
    fn drop(&mut self) {
        let Some(mut child) = self.0.take() else {
            return;
        };
        drop(child.kill());
        drop(child.wait());
    }
}

/// Reports whether `/proc/<pid>` exists, so a zombie differs from a reaped
/// child.
pub(super) fn proc_entry_exists(pid: u32) -> bool {
    Dir::open_ambient_dir(format!("/proc/{pid}"), ambient_authority()).is_ok()
}

/// Reports whether `/proc/<pid>` shows a zombie, so the child has exited but
/// its handle has not yet been waited on.
pub(super) fn proc_is_zombie(pid: u32) -> bool {
    let Ok(proc_dir) = Dir::open_ambient_dir("/proc", ambient_authority()) else {
        return false;
    };
    let Ok(stat) = proc_dir.read_to_string(format!("{pid}/stat")) else {
        return false;
    };
    stat.rsplit_once(')')
        .is_some_and(|(_, rest)| rest.trim_start().starts_with('Z'))
}

/// Polls `condition` for up to the process-wait deadline.
fn wait_for_process_state(condition: impl Fn() -> bool) -> bool {
    let deadline = Instant::now() + Duration::from_secs(3);
    while Instant::now() < deadline {
        if condition() {
            return true;
        }
        thread::sleep(Duration::from_millis(20));
    }
    condition()
}

/// Waits for the child to disappear from `/proc`, meaning it was reaped.
pub(super) fn wait_until_reaped(pid: u32) -> bool {
    wait_for_process_state(|| !proc_entry_exists(pid))
}

/// Waits for the child to become a zombie without waiting on its handle.
pub(super) fn wait_until_zombie(pid: u32) -> bool { wait_for_process_state(|| proc_is_zombie(pid)) }
