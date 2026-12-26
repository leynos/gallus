//! Shared monotonic clock for the Python boundary.
//!
//! The pool and its cancellation wait loop measure elapsed time through one
//! injected clock instead of reading wall time directly, so dispatch time and
//! boundary telemetry follow the same timing source.

use std::{sync::Arc, time::Instant};

/// A monotonic timing source injected at the Python boundary.
pub(crate) trait Clock: Send + Sync {
    /// Returns the current monotonic instant.
    fn now(&self) -> Instant;
}

/// The production monotonic clock.
pub(crate) struct SystemClock;

impl Clock for SystemClock {
    fn now(&self) -> Instant { Instant::now() }
}

/// A shared clock handle for the pool and its cancellation observer.
pub(crate) type SharedClock = Arc<dyn Clock>;
