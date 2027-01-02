//! Identity-safe cleanup for the labelled stranger in pool panic tests.
//!
//! The stand-in CLI records the stranger's PID and process start time. The
//! guard opens a pidfd while that identity still matches and signals only the
//! retained handle, so a recycled PID can never be killed in the stranger's
//! place.

use std::{
    os::fd::OwnedFd,
    path::{Path, PathBuf},
};

use cap_std::{ambient_authority, fs::Dir};
use rustix::process::{Pid, PidfdFlags, Signal, pidfd_open, pidfd_send_signal};

/// Kills the labelled stranger left by the stand-in CLI, even on test failure.
///
/// The handle is a pidfd opened while the process start time still matches the
/// value recorded by the stand-in, so a recycled PID can never receive the
/// signal in the stranger's place.
pub(crate) struct StrangerGuard {
    handoff: PathBuf,
    handle: Option<OwnedFd>,
}

impl StrangerGuard {
    /// Creates a guard that has not yet opened the stranger handle.
    pub(crate) fn new(handoff: PathBuf) -> Self {
        Self {
            handoff,
            handle: None,
        }
    }

    /// Opens and verifies the stranger pidfd, returning whether one is held.
    pub(crate) fn retain_verified(&mut self) -> bool {
        if self.handle.is_some() {
            return true;
        }
        self.handle = open_verified_handle(&self.handoff);
        self.handle.is_some()
    }
}

impl Drop for StrangerGuard {
    fn drop(&mut self) {
        if !self.retain_verified() {
            return;
        }
        if let Some(handle) = self.handle.take() {
            let _ = pidfd_send_signal(&handle, Signal::KILL);
        }
    }
}

/// Opens a pidfd and verifies that it still refers to the recorded process.
///
/// The descriptor is opened before reading the start time so a PID reused
/// between the read and the syscall cannot be accepted: the post-open start
/// time check rejects any descriptor that no longer matches the marker.
fn open_verified_handle(handoff: &Path) -> Option<OwnedFd> {
    let directory = Dir::open_ambient_dir(handoff, ambient_authority()).ok()?;
    let text = String::from_utf8(directory.read("stranger.handle").ok()?).ok()?;
    let mut fields = text.split_whitespace();
    let raw_pid = fields.next()?.parse::<i32>().ok()?;
    let expected_start = fields.next()?.parse::<u64>().ok()?;
    let pid = Pid::from_raw(raw_pid)?;
    let handle = pidfd_open(pid, PidfdFlags::empty()).ok()?;
    if process_start_time(raw_pid) != Some(expected_start) {
        return None;
    }
    Some(handle)
}

/// Reads field 22 (start time) from `/proc/<pid>/stat`.
fn process_start_time(pid: i32) -> Option<u64> {
    let proc_root = Dir::open_ambient_dir("/proc", ambient_authority()).ok()?;
    let text = proc_root.read_to_string(format!("{pid}/stat")).ok()?;
    let (_, tail) = text.rsplit_once(')')?;
    tail.split_whitespace().nth(19)?.parse().ok()
}
