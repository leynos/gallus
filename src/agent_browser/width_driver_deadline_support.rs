//! Deterministic clock, admission gate and marker-CLI helpers for
//! launch-deadline tests.
//!
//! A manual clock lets a test advance time across a gated dispatch or lease
//! acquisition without wall-clock sleeps. The lease gate clock recognises a
//! real case directory created by the adapter and holds the first deadline read
//! after lease acquisition until the test releases it past the budget.

use std::{
    path::{Path, PathBuf},
    sync::{
        Arc,
        Mutex,
        atomic::{AtomicBool, AtomicU64, Ordering},
        mpsc,
    },
    time::{Duration, Instant},
};

use cap_std::{
    ambient_authority,
    fs::{Dir, Permissions, PermissionsExt as _},
};
use tempfile::TempDir;

use crate::agent_browser::{
    admission::{Admission, AdmissionGuard, SharedAdmission},
    trace::Clock,
};

/// A monotonic clock whose offset advances only when a test calls `advance`.
pub(super) struct ManualClock {
    base: Instant,
    offset_nanos: AtomicU64,
    ticks: AtomicU64,
}

impl ManualClock {
    pub(super) fn new() -> Self {
        Self {
            base: Instant::now(),
            offset_nanos: AtomicU64::new(0),
            ticks: AtomicU64::new(0),
        }
    }

    pub(super) fn advance(&self, duration: Duration) {
        let nanos = u64::try_from(duration.as_nanos()).unwrap_or(u64::MAX);
        self.offset_nanos.fetch_add(nanos, Ordering::SeqCst);
    }

    pub(super) fn ticks(&self) -> u64 { self.ticks.load(Ordering::Relaxed) }
}

impl Clock for ManualClock {
    fn now(&self) -> Instant {
        self.ticks.fetch_add(1, Ordering::Relaxed);
        let nanos = self.offset_nanos.load(Ordering::SeqCst);
        self.base
            .checked_add(Duration::from_nanos(nanos))
            .unwrap_or(self.base)
    }
}

/// An admission seam that blocks `try_acquire` until the test releases it.
pub(super) struct GatedAdmission {
    inner: Arc<SharedAdmission>,
    reached: mpsc::Sender<()>,
    release: Mutex<mpsc::Receiver<()>>,
}

impl GatedAdmission {
    pub(super) fn new(
        inner: Arc<SharedAdmission>,
        reached: mpsc::Sender<()>,
        release: mpsc::Receiver<()>,
    ) -> Self {
        Self {
            inner,
            reached,
            release: Mutex::new(release),
        }
    }
}

impl Admission for GatedAdmission {
    fn try_acquire(&self) -> Option<AdmissionGuard> {
        let _ = self.reached.send(()).ok();
        let released = self.release.lock().is_ok_and(|receiver| {
            matches!(
                receiver.recv_timeout(Duration::from_secs(5)),
                Ok(()) | Err(mpsc::RecvTimeoutError::Disconnected)
            )
        });
        if !released {
            return None;
        }
        self.inner.try_acquire()
    }
}

/// A clock that gates the first deadline read after a lease directory exists.
pub(super) struct LeaseGateClock {
    base: Instant,
    root: PathBuf,
    reached: mpsc::Sender<()>,
    release: Mutex<mpsc::Receiver<()>>,
    expired_after: Duration,
    has_gated: AtomicBool,
}

impl LeaseGateClock {
    pub(super) fn new(
        root: PathBuf,
        reached: mpsc::Sender<()>,
        release: mpsc::Receiver<()>,
        expired_after: Duration,
    ) -> Self {
        Self {
            base: Instant::now(),
            root,
            reached,
            release: Mutex::new(release),
            expired_after,
            has_gated: AtomicBool::new(false),
        }
    }

    fn expired_now(&self) -> Instant {
        self.base
            .checked_add(self.expired_after)
            .unwrap_or(self.base)
    }

    fn has_case_directory(&self) -> bool {
        let Ok(directory) = Dir::open_ambient_dir(&self.root, ambient_authority()) else {
            return false;
        };
        let Ok(entries) = directory.entries() else {
            return false;
        };
        entries
            .filter_map(Result::ok)
            .any(|entry| entry.file_name().to_string_lossy().starts_with("case-"))
    }
}

impl Clock for LeaseGateClock {
    fn now(&self) -> Instant {
        if self.has_gated.load(Ordering::SeqCst) {
            return self.expired_now();
        }
        if !self.has_case_directory() || self.has_gated.swap(true, Ordering::SeqCst) {
            return self.base;
        }
        let _ = self.reached.send(()).ok();
        if let Ok(receiver) = self.release.lock() {
            let _ = receiver.recv_timeout(Duration::from_secs(5)).ok();
        }
        self.expired_now()
    }
}

/// Writes a marker CLI that proves whether a stage child ever launched.
pub(super) fn write_marker_cli(fixture: &TempDir, marker: &Path) -> std::io::Result<PathBuf> {
    let directory = Dir::open_ambient_dir(fixture.path(), ambient_authority())?;
    let escaped = marker.to_string_lossy().replace('\'', "'\\''");
    directory.write(
        "marker-cli",
        format!("#!/bin/sh\nprintf spawned > '{escaped}'\n"),
    )?;
    directory.set_permissions("marker-cli", Permissions::from_mode(0o755))?;
    Ok(fixture.path().join("marker-cli"))
}
