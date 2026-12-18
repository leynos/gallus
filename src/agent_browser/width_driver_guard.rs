//! Test guards that kill and reap owned child processes on drop.

use std::{
    io,
    process::{Child, ExitStatus},
    time::Duration,
};

use wait_timeout::ChildExt;

/// Owns a spawned child and ensures it is killed and reaped if the test unwinds.
///
/// The guard tracks whether the child has already been reaped through
/// [`ChildGuard::try_wait`] or [`ChildGuard::wait_timeout`], so its drop never
/// signals a recycled identifier after the child exited normally.
pub(super) struct ChildGuard {
    child: Child,
    reaped: bool,
}

impl ChildGuard {
    pub(super) const fn new(child: Child) -> Self {
        Self {
            child,
            reaped: false,
        }
    }

    pub(super) fn id(&self) -> u32 { self.child.id() }

    pub(super) fn try_wait(&mut self) -> io::Result<Option<ExitStatus>> {
        let status = self.child.try_wait()?;
        if status.is_some() {
            self.reaped = true;
        }
        Ok(status)
    }

    pub(super) fn wait_timeout(&mut self, timeout: Duration) -> io::Result<Option<ExitStatus>> {
        let status = self.child.wait_timeout(timeout)?;
        if status.is_some() {
            self.reaped = true;
        }
        Ok(status)
    }

    pub(super) fn kill_and_reap(&mut self) {
        if self.reaped {
            return;
        }
        drop(self.child.kill());
        drop(self.child.wait());
        self.reaped = true;
    }
}

impl Drop for ChildGuard {
    fn drop(&mut self) { self.kill_and_reap(); }
}
