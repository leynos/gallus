//! Process-wide admission for the single active browser case.
//!
//! The plan admits one active case per process, shared across every pool. A
//! gate is an owned guard rather than a held mutex: acquiring it is a
//! compare-and-swap, and dropping it releases the slot. Tests can inject an
//! always-open gate so independent cases do not contend, while a dedicated
//! contention test injects the real process-wide gate into two adapters.

use std::sync::atomic::{AtomicBool, Ordering};

/// One held admission slot, released on drop.
///
/// The guard owns the release action, so the slot cannot outlive the case that
/// acquired it and an early return cannot leak the admission.
pub(crate) struct AdmissionGuard {
    release: Option<Box<dyn FnOnce() + Send + Sync>>,
}

impl AdmissionGuard {
    fn guarded(release: impl FnOnce() + Send + Sync + 'static) -> Self {
        Self {
            release: Some(Box::new(release)),
        }
    }

    /// Keeps this admission held for the rest of the process because cleanup
    /// left process ownership unverified.
    ///
    /// Consuming the guard without running its release action is the explicit
    /// safe failure policy: no replacement browser case may be admitted while
    /// an unverified tree could still be live. The owning adapter also
    /// quarantines its slot, so repeated cases on that adapter report
    /// `Quarantined` rather than `Busy`.
    pub(crate) fn withhold(mut self) { self.release = None; }

    #[cfg(test)]
    const fn open() -> Self { Self { release: None } }
}

impl Drop for AdmissionGuard {
    fn drop(&mut self) {
        if let Some(release) = self.release.take() {
            release();
        }
    }
}

/// Excludes concurrent cases.
pub(crate) trait Admission: Send + Sync {
    /// Takes the slot, or returns `None` while another case holds it.
    fn try_acquire(&self) -> Option<AdmissionGuard>;
}

/// The process-wide gate shared by every adapter in this process.
pub(crate) struct GlobalAdmission;

static CASE_ACTIVE: AtomicBool = AtomicBool::new(false);

impl Admission for GlobalAdmission {
    fn try_acquire(&self) -> Option<AdmissionGuard> {
        CASE_ACTIVE
            .compare_exchange(false, true, Ordering::Acquire, Ordering::Relaxed)
            .ok()
            .map(|_| AdmissionGuard::guarded(|| CASE_ACTIVE.store(false, Ordering::Release)))
    }
}

/// A standalone gate several adapters can share, for deterministic tests.
#[cfg(test)]
#[derive(Debug, Clone, Default)]
pub(crate) struct SharedAdmission {
    active: std::sync::Arc<AtomicBool>,
}

#[cfg(test)]
impl Admission for SharedAdmission {
    fn try_acquire(&self) -> Option<AdmissionGuard> {
        self.active
            .compare_exchange(false, true, Ordering::Acquire, Ordering::Relaxed)
            .ok()
            .map(|_| {
                let active = std::sync::Arc::clone(&self.active);
                AdmissionGuard::guarded(move || active.store(false, Ordering::Release))
            })
    }
}

/// A gate that never excludes, for tests with independent cases.
#[cfg(test)]
#[derive(Debug, Default)]
pub(crate) struct OpenAdmission;

#[cfg(test)]
impl Admission for OpenAdmission {
    fn try_acquire(&self) -> Option<AdmissionGuard> { Some(AdmissionGuard::open()) }
}
