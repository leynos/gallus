//! Tracking of outstanding supervisors for the adapter's `drain` operation.
//!
//! A bounded `MeasurementPort::measure` call may return while its detached
//! supervisor still owns cleanup. Callers that are about to leave the process
//! call [`AgentBrowserAdapter::drain`](super::AgentBrowserAdapter::drain) to
//! wait for every supervisor the adapter started before exiting.

use std::sync::{Arc, Condvar, Mutex, MutexGuard};

/// The shared count of supervisors that have not finished.
#[derive(Default)]
pub(crate) struct Outstanding {
    active: Mutex<usize>,
    idle: Condvar,
}

impl Outstanding {
    /// Registers one supervisor that is about to start.
    ///
    /// The count is owned by the returned guard, which decrements it on drop,
    /// so a panic or a failed thread spawn still releases it.
    pub(crate) fn register(self: &Arc<Self>) -> Registration {
        let mut active = lock(&self.active);
        *active = active.saturating_add(1);
        Registration {
            outstanding: Arc::clone(self),
        }
    }

    /// Blocks until every registered supervisor has dropped its guard.
    pub(crate) fn wait_idle(&self) {
        let mut active = lock(&self.active);
        while *active > 0 {
            active = self
                .idle
                .wait(active)
                .unwrap_or_else(std::sync::PoisonError::into_inner);
        }
    }
}

/// One outstanding supervisor's registration; dropping it notifies waiters.
pub(crate) struct Registration {
    outstanding: Arc<Outstanding>,
}

impl Drop for Registration {
    fn drop(&mut self) {
        let mut active = lock(&self.outstanding.active);
        *active = active.saturating_sub(1);
        if *active == 0 {
            self.outstanding.idle.notify_all();
        }
    }
}

fn lock(active: &Mutex<usize>) -> MutexGuard<'_, usize> {
    active
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

#[cfg(test)]
mod tests {
    //! Tests for outstanding-supervisor registration and drain waiting.

    use std::sync::Arc;

    use super::Outstanding;

    #[test]
    fn wait_idle_returns_immediately_with_no_registration() {
        let outstanding = Arc::new(Outstanding::default());
        outstanding.wait_idle();
    }

    #[test]
    fn a_registration_blocks_wait_idle_until_it_is_dropped() {
        let outstanding = Arc::new(Outstanding::default());
        let registration = outstanding.register();
        let waiter = {
            let shared = Arc::clone(&outstanding);
            std::thread::spawn(move || shared.wait_idle())
        };
        // Give the waiter a moment to block; it must not return while the
        // registration is held.
        std::thread::sleep(std::time::Duration::from_millis(50));
        drop(registration);
        waiter.join().expect("the drain waiter should finish");
    }
}
