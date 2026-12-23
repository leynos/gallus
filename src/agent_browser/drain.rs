//! Tracking of outstanding supervisors for the adapter's `drain` operation.
//!
//! A bounded `MeasurementPort::measure` call may return while its detached
//! supervisor still owns cleanup. Callers that are about to leave the process
//! call [`AgentBrowserAdapter::drain`](super::AgentBrowserAdapter::drain), or
//! hold the [`DrainGuard`] returned by
//! [`AgentBrowserAdapter::drain_guard`](super::AgentBrowserAdapter::drain_guard)
//! so an unwinding scope still waits for every supervisor to finish cleanup.

use std::sync::{Arc, Condvar, Mutex, MutexGuard};

use super::AgentBrowserAdapter;

/// The process-wide count of outstanding supervisors for the gauge.
static OUTSTANDING_SUPERVISORS: Mutex<usize> = Mutex::new(0);

/// A guard that waits for an adapter's outstanding supervisors when dropped.
///
/// Hold this guard across assertions that may unwind after a bounded case
/// returns with cleanup pending. Call [`DrainGuard::drain`] explicitly before
/// inspecting process survivors; dropping the guard repeats the wait during
/// unwinding.
pub struct DrainGuard {
    adapter: AgentBrowserAdapter,
}

impl DrainGuard {
    pub(super) const fn new(adapter: AgentBrowserAdapter) -> Self { Self { adapter } }

    /// Blocks until every supervisor registered by the adapter has finished
    /// cleanup and released its slot and admission.
    ///
    /// # Examples
    ///
    /// ```
    /// use std::path::PathBuf;
    ///
    /// use gallus::agent_browser::{AgentBrowserAdapter, AgentBrowserConfig};
    ///
    /// let adapter = AgentBrowserAdapter::new(AgentBrowserConfig::new(
    ///     PathBuf::from("/usr/bin/agent-browser"),
    ///     PathBuf::from("/tmp/gallus-drain-example"),
    /// ));
    /// let guard = adapter.drain_guard();
    /// guard.drain();
    /// ```
    pub fn drain(&self) { self.adapter.drain(); }
}

impl Drop for DrainGuard {
    fn drop(&mut self) { self.adapter.drain(); }
}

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
        record_registered_supervisor();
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
        record_finished_supervisor();
    }
}

/// Records one newly registered supervisor in the process-wide gauge.
fn record_registered_supervisor() { adjust_outstanding_supervisors(true); }

/// Records one finished supervisor in the process-wide gauge.
fn record_finished_supervisor() { adjust_outstanding_supervisors(false); }

/// Updates the bounded gauge without adapter or request labels.
fn adjust_outstanding_supervisors(is_starting: bool) {
    let mut count = OUTSTANDING_SUPERVISORS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    *count = if is_starting {
        count.saturating_add(1)
    } else {
        count.saturating_sub(1)
    };
    let bounded = u32::try_from(*count).unwrap_or(u32::MAX);
    metrics::gauge!("gallus.browser.case.outstanding_supervisors").set(f64::from(bounded));
}

fn lock(active: &Mutex<usize>) -> MutexGuard<'_, usize> {
    active
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

#[cfg(test)]
mod tests {
    //! Tests for outstanding-supervisor registration and drain waiting.

    use std::{
        sync::{Arc, mpsc},
        time::Duration,
    };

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
        let (done_tx, done_rx) = mpsc::channel();
        let waiter = {
            let shared = Arc::clone(&outstanding);
            std::thread::spawn(move || {
                shared.wait_idle();
                done_tx
                    .send(())
                    .expect("the drain waiter completion should be received");
            })
        };
        assert!(
            matches!(
                done_rx.recv_timeout(Duration::from_millis(100)),
                Err(mpsc::RecvTimeoutError::Timeout)
            ),
            "wait_idle must not finish while a registration is held"
        );
        drop(registration);
        done_rx
            .recv_timeout(Duration::from_secs(5))
            .expect("wait_idle must finish once the registration is dropped");
        waiter.join().expect("the drain waiter should finish");
    }
}
