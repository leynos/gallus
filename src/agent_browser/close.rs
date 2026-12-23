//! Session close through the injected process runner.

use std::{ffi::OsString, time::Duration};

use super::{AgentBrowserAdapter, Lease, lease::environment, process::ProcessSpec};
use crate::case::{CancellationToken, MeasurementFailure};

impl AgentBrowserAdapter {
    pub(super) fn close_session(
        &self,
        lease: &Lease,
        budget: Duration,
        cancellation: Option<CancellationToken>,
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
            deadline: budget,
            cancellation,
            started_event: None,
        };
        match self.support.runner.run(&spec) {
            Ok(output) if output.status == Some(0) => None,
            Ok(output) => Some(MeasurementFailure::Cleanup(format!(
                "close exited with status {:?}; diagnostics suppressed",
                output.status
            ))),
            // A cancellation stopping the graceful close is the goal of the
            // request, not a close failure; the survivor scan that follows
            // decides whether the tree was truly terminated.
            Err(MeasurementFailure::Cancelled) => None,
            Err(error) => Some(MeasurementFailure::Cleanup(error.to_string())),
        }
    }
}
