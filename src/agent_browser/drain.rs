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

    /// Blocks until every registered supervisor finishes its cleanup attempt
    /// and releases its slot. Inspect cleanup failures: unverified ownership
    /// can leave resources and withhold admission after this method returns.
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
    /// so a panic or a failed thread spawn still releases it. The aggregate
    /// gauge handle is resolved once here, on the registering thread, and
    /// stored in the guard so its matching decrement always reaches the same
    /// recorder even though registration and drop run on different threads.
    /// A recorder installed after registration therefore never observes a lone
    /// decrement from this registration.
    pub(crate) fn register(self: &Arc<Self>) -> Registration {
        let mut active = lock(&self.active);
        let gauge = metrics::gauge!("gallus.browser.case.outstanding_supervisors");
        gauge.increment(1.0);
        *active = active.saturating_add(1);
        Registration {
            outstanding: Arc::clone(self),
            gauge,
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
    gauge: metrics::Gauge,
}

impl Drop for Registration {
    fn drop(&mut self) {
        let mut active = lock(&self.outstanding.active);
        *active = active.saturating_sub(1);
        if *active == 0 {
            self.outstanding.idle.notify_all();
        }
        self.gauge.decrement(1.0);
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

    use std::{
        panic::{AssertUnwindSafe, catch_unwind},
        sync::{Arc, mpsc},
        time::Duration,
    };

    use metrics::{
        Counter,
        Gauge,
        GaugeFn,
        Histogram,
        Key,
        KeyName,
        Metadata,
        Recorder,
        SharedString,
        Unit,
    };

    use super::{Outstanding, lock};

    #[derive(Clone, Copy)]
    enum PanicPoint {
        Register,
        Increment,
        Decrement,
    }

    struct PanicRecorder(PanicPoint);

    impl Recorder for PanicRecorder {
        fn describe_counter(&self, _: KeyName, _: Option<Unit>, _: SharedString) {}
        fn describe_gauge(&self, _: KeyName, _: Option<Unit>, _: SharedString) {}
        fn describe_histogram(&self, _: KeyName, _: Option<Unit>, _: SharedString) {}
        fn register_counter(&self, _: &Key, _: &Metadata<'_>) -> Counter { Counter::noop() }
        fn register_histogram(&self, _: &Key, _: &Metadata<'_>) -> Histogram { Histogram::noop() }
        fn register_gauge(&self, _: &Key, _: &Metadata<'_>) -> Gauge {
            assert!(
                !matches!(self.0, PanicPoint::Register),
                "injected gauge registration panic"
            );
            Gauge::from_arc(Arc::new(PanicGauge(self.0)))
        }
    }

    struct PanicGauge(PanicPoint);

    impl GaugeFn for PanicGauge {
        fn increment(&self, _: f64) {
            assert!(
                !matches!(self.0, PanicPoint::Increment),
                "injected gauge increment panic"
            );
        }
        fn decrement(&self, _: f64) {
            assert!(
                !matches!(self.0, PanicPoint::Decrement),
                "injected gauge decrement panic"
            );
        }
        fn set(&self, _: f64) {}
    }

    #[rstest::rstest]
    #[case(PanicPoint::Register)]
    #[case(PanicPoint::Increment)]
    fn a_registration_telemetry_panic_does_not_leave_an_outstanding_count(
        #[case] point: PanicPoint,
    ) {
        let outstanding = Arc::new(Outstanding::default());
        let result = catch_unwind(AssertUnwindSafe(|| {
            metrics::with_local_recorder(&PanicRecorder(point), || outstanding.register())
        }));
        assert!(
            result.is_err(),
            "the selected telemetry callback must panic"
        );
        assert_eq!(
            *lock(&outstanding.active),
            0,
            "a failed registration must not retain an outstanding count"
        );
    }

    #[test]
    fn a_decrement_panic_still_wakes_a_waiting_drain() {
        let outstanding = Arc::new(Outstanding::default());
        let registration =
            metrics::with_local_recorder(&PanicRecorder(PanicPoint::Decrement), || {
                outstanding.register()
            });
        let (ready_tx, ready_rx) = mpsc::channel();
        let (done_tx, done_rx) = mpsc::channel();
        let shared = Arc::clone(&outstanding);
        let waiter = std::thread::spawn(move || {
            let mut active = lock(&shared.active);
            assert_eq!(
                *active, 1,
                "the waiter must observe the outstanding registration"
            );
            ready_tx
                .send(())
                .expect("the waiter handoff should be received");
            while *active > 0 {
                active = shared
                    .idle
                    .wait(active)
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
            }
            done_tx
                .send(())
                .expect("the drain completion should be received");
        });
        ready_rx
            .recv_timeout(Duration::from_secs(5))
            .expect("the waiter must reach the condition-variable wait");
        let panic = catch_unwind(AssertUnwindSafe(|| drop(registration)));
        let completed = done_rx.recv_timeout(Duration::from_secs(5));
        outstanding.idle.notify_all();
        waiter.join().expect("the drain waiter must finish");
        assert!(panic.is_err(), "the injected decrement must panic");
        assert!(
            completed.is_ok(),
            "a decrement panic must still wake the drain waiter"
        );
    }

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
