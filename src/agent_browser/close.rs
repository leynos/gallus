//! Session close through the injected process runner.

use std::{ffi::OsString, time::Duration};

use super::{AgentBrowserAdapter, Lease, lease::environment, process::ProcessSpec};
use crate::case::MeasurementFailure;

impl AgentBrowserAdapter {
    pub(super) fn close_session(
        &self,
        lease: &Lease,
        budget: Duration,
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
            cancellation: None,
            started_event: None,
        };
        match self.support.runner.run(&spec) {
            Ok(output) if output.status == Some(0) => None,
            Ok(output) => Some(MeasurementFailure::Cleanup(format!(
                "close exited with status {:?}; diagnostics suppressed",
                output.status
            ))),
            Err(error) => Some(MeasurementFailure::Cleanup(error.to_string())),
        }
    }
}
