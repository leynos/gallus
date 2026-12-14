//! Process-wide admission for the single active browser case.
//!
//! The plan admits one active case per process, shared across every pool. A
//! gate is an owned token rather than a held mutex: acquiring it is a
//! compare-and-swap, and dropping it releases the slot. Tests can inject an
//! always-open gate so independent cases do not contend, while a dedicated
//! contention test injects the real process-wide gate into two adapters.

use std::sync::atomic::{AtomicBool, Ordering};

/// One held admission slot, released on drop.
pub(crate) trait AdmissionToken {}

/// Excludes concurrent cases.
pub(crate) trait Admission: Send + Sync {
    /// Takes the slot, or returns `None` while another case holds it.
    fn try_acquire(&self) -> Option<Box<dyn AdmissionToken>>;
}

/// The process-wide gate shared by every adapter in this process.
pub(crate) struct GlobalAdmission;

static CASE_ACTIVE: AtomicBool = AtomicBool::new(false);

struct GlobalToken;

impl AdmissionToken for GlobalToken {}

impl Drop for GlobalToken {
    fn drop(&mut self) { CASE_ACTIVE.store(false, Ordering::Release); }
}

impl Admission for GlobalAdmission {
    fn try_acquire(&self) -> Option<Box<dyn AdmissionToken>> {
        CASE_ACTIVE
            .compare_exchange(false, true, Ordering::Acquire, Ordering::Relaxed)
            .ok()
            .map(|_| Box::new(GlobalToken) as Box<dyn AdmissionToken>)
    }
}

/// A standalone gate several adapters can share, for deterministic tests.
#[cfg(test)]
#[derive(Debug, Clone, Default)]
pub(crate) struct SharedAdmission {
    active: std::sync::Arc<AtomicBool>,
}

#[cfg(test)]
struct SharedToken {
    active: std::sync::Arc<AtomicBool>,
}

#[cfg(test)]
impl AdmissionToken for SharedToken {}

#[cfg(test)]
impl Drop for SharedToken {
    fn drop(&mut self) { self.active.store(false, Ordering::Release); }
}

#[cfg(test)]
impl Admission for SharedAdmission {
    fn try_acquire(&self) -> Option<Box<dyn AdmissionToken>> {
        self.active
            .compare_exchange(false, true, Ordering::Acquire, Ordering::Relaxed)
            .ok()
            .map(|_| {
                Box::new(SharedToken {
                    active: std::sync::Arc::clone(&self.active),
                }) as Box<dyn AdmissionToken>
            })
    }
}

/// A gate that never excludes, for tests with independent cases.
#[cfg(test)]
#[derive(Debug, Default)]
pub(crate) struct OpenAdmission;

#[cfg(test)]
struct OpenToken;

#[cfg(test)]
impl AdmissionToken for OpenToken {}

#[cfg(test)]
impl Admission for OpenAdmission {
    fn try_acquire(&self) -> Option<Box<dyn AdmissionToken>> { Some(Box::new(OpenToken)) }
}
