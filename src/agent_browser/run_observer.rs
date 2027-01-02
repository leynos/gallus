//! Caller-boundary telemetry for one supervised case run.
//!
//! Waiting and cancellation methods on `CaseRun` are read-only in effect. A
//! caller that observes a cancellation request or a pending wait expiry
//! reports it through [`CaseRunObserver`], keeping metrics and tracing at the
//! boundary rather than hidden inside query methods.

use std::{sync::Arc, time::Duration};

use super::RunShared;
use crate::agent_browser::trace::{record_cancellation_request, record_pending_expiry};

/// Observes caller-visible transitions for one supervised case run.
#[derive(Clone)]
pub struct CaseRunObserver {
    shared: Arc<RunShared>,
}

impl CaseRunObserver {
    pub(super) const fn new(shared: Arc<RunShared>) -> Self { Self { shared } }

    /// Records that cancellation was requested for this run.
    pub fn cancellation_requested(&self) {
        record_cancellation_request(self.shared.adapter_id, self.shared.generation_value());
    }

    /// Records that the caller's wait expired while cleanup remained pending.
    ///
    /// # Parameters
    ///
    /// - `elapsed`: the caller's measured wait interval.
    pub fn pending_expiry(&self, elapsed: Duration) {
        record_pending_expiry(
            self.shared.adapter_id,
            self.shared.generation_value(),
            elapsed,
        );
    }
}
