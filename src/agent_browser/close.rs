//! Session close through the injected process runner.

use std::{ffi::OsString, time::Duration};

use super::{
    AgentBrowserAdapter,
    Lease,
    lease::environment,
    process::{Deadline, ProcessSpec},
};
use crate::case::{CancellationToken, MeasurementFailure};

/// The bounded graceful-close request selected by cleanup.
pub(super) struct CloseRequest {
    /// Maximum time granted to the close invocation.
    pub(super) budget: Duration,
    /// Cancellation token forwarded to a close that can still be interrupted.
    pub(super) cancellation: Option<CancellationToken>,
    /// Whether cancellation had already capped the close deadline.
    pub(super) is_cancellation_capped: bool,
}

impl AgentBrowserAdapter {
    pub(super) fn close_session(
        &self,
        lease: &Lease,
        request: &CloseRequest,
    ) -> Option<MeasurementFailure> {
        let spec = ProcessSpec {
            program: self.config.executable.clone(),
            arguments: vec![
                OsString::from("--session"),
                OsString::from(&lease.session),
                OsString::from("--namespace"),
                OsString::from(&lease.namespace),
                OsString::from("close"),
            ],
            environment: environment(lease),
            working_directory: Some(lease.base.clone()),
            stdin: Vec::new(),
            deadline: Deadline::after(request.budget),
            cancellation: request.cancellation.clone(),
            started_event: None,
        };
        let outcome = self.support.runner.run(&spec);
        self.close_failure(lease, request, &outcome)
    }

    /// Interprets the bounded close outcome and records a cancellation cap.
    fn close_failure(
        &self,
        lease: &Lease,
        request: &CloseRequest,
        outcome: &Result<super::process::ProcessOutput, MeasurementFailure>,
    ) -> Option<MeasurementFailure> {
        match outcome {
            Ok(output) if output.status == Some(0) => None,
            Ok(output) => Some(MeasurementFailure::Cleanup(format!(
                "close exited with status {:?}; diagnostics suppressed",
                output.status
            ))),
            // A cancellation stopping the graceful close is the goal of the
            // request, not a close failure; the survivor scan that follows
            // decides whether the tree was truly terminated.
            Err(MeasurementFailure::Cancelled { .. }) => None,
            // An already-requested cancellation caps the close so it cannot
            // consume the verification allowance. Reaching that cap is the
            // bounded outcome, not evidence of a failed close: the survivor
            // scan below still decides whether owned state survived.
            Err(MeasurementFailure::Timeout { .. }) if request.is_cancellation_capped => {
                self.record_capped_timeout(lease);
                None
            }
            Err(error) => Some(MeasurementFailure::Cleanup(error.to_string())),
        }
    }

    /// Records that a cancellation-capped close reached its deadline and left
    /// termination to the survivor scan.
    fn record_capped_timeout(&self, lease: &Lease) {
        tracing::info!(
            adapter_id = self.id,
            generation = lease.generation,
            category = "cleanup",
            "browser close reached the cancellation cap; survivor scan decides cleanup"
        );
    }
}
