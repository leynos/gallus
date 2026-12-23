//! Classification of process wait and output-drain outcomes.
//!
//! The runner keeps waiting, reaping and draining under one deadline. This
//! module turns those observations into a failure precedence that never hides
//! an unconfirmed teardown behind a timeout, a cancellation, or a wait error.

use std::process::ExitStatus;

use super::process::{ProcessFailure, ProcessOutput};
use crate::case::{BatchOutcome, MeasurementFailure};

/// The outcome of waiting for the child to exit.
pub(super) struct WaitOutcome {
    status: Option<i32>,
    is_timed_out: bool,
    is_cancelled: bool,
    wait_error: Option<String>,
}

impl WaitOutcome {
    #[cfg(test)]
    pub(super) const fn classify_for_test(status: Option<i32>) -> Self {
        Self {
            status,
            is_timed_out: false,
            is_cancelled: false,
            wait_error: None,
        }
    }

    #[cfg(test)]
    pub(super) const fn classify_cancelled_for_test() -> Self {
        Self {
            status: None,
            is_timed_out: false,
            is_cancelled: true,
            wait_error: None,
        }
    }

    /// Classifies the wait result.
    pub(super) fn classify(wait: std::io::Result<Option<ExitStatus>>, is_cancelled: bool) -> Self {
        match wait {
            Ok(Some(status)) => Self {
                status: status.code(),
                is_timed_out: false,
                is_cancelled: false,
                wait_error: None,
            },
            Ok(None) if is_cancelled => Self {
                status: None,
                is_timed_out: false,
                is_cancelled: true,
                wait_error: None,
            },
            Ok(None) => Self {
                status: None,
                is_timed_out: true,
                is_cancelled: false,
                wait_error: None,
            },
            Err(error) => Self {
                status: None,
                is_timed_out: false,
                is_cancelled: false,
                wait_error: Some(error.to_string()),
            },
        }
    }

    /// Whether the child must be terminated before its streams are read.
    pub(super) const fn is_unsettled(&self) -> bool {
        self.is_timed_out || self.is_cancelled || self.wait_error.is_some()
    }
}

/// The result of draining the child's output streams.
pub(super) enum Collection {
    /// Both streams closed within the drain deadline.
    Complete { stdout: Vec<u8>, is_truncated: bool },
    /// The drain deadline elapsed or cancellation stopped it; teardown reports
    /// whether termination was confirmed.
    Open {
        teardown: Result<(), String>,
        cancelled: bool,
    },
}

/// Combines the wait and collection observations with failure precedence,
/// retaining any observed non-zero exit for the batch progress tracker.
pub(super) fn resolve(
    wait: WaitOutcome,
    collected: Collection,
) -> Result<ProcessOutput, ProcessFailure> {
    let observed = observed_batch(wait.status);
    if let Some(detail) = wait.wait_error {
        return Err(ProcessFailure::new(
            wait_error_failure(&detail, &collected),
            observed,
        ));
    }
    if wait.is_cancelled {
        return cancellation_outcome(collected, wait.status)
            .map_err(|failure| ProcessFailure::new(failure, observed));
    }
    if wait.is_timed_out {
        return timeout_outcome(collected)
            .map_err(|failure| ProcessFailure::new(failure, observed));
    }
    match collected {
        Collection::Complete {
            stdout,
            is_truncated,
        } => Ok(ProcessOutput {
            status: wait.status,
            stdout,
            is_truncated,
        }),
        Collection::Open {
            teardown: Ok(()),
            cancelled: true,
        } => Err(ProcessFailure::new(
            MeasurementFailure::Cancelled { batch: observed },
            observed,
        )),
        Collection::Open {
            teardown: Ok(()),
            cancelled: false,
        } => Err(ProcessFailure::new(
            MeasurementFailure::Transport(
                "the measurement process left its output streams open".to_owned(),
            ),
            observed,
        )),
        Collection::Open {
            teardown: Err(error),
            cancelled: true,
        } => Err(ProcessFailure::new(
            MeasurementFailure::Transport(format!(
                "cannot confirm termination after cancellation; teardown failed: {error}"
            )),
            observed,
        )),
        Collection::Open {
            teardown: Err(error),
            cancelled: false,
        } => Err(ProcessFailure::new(
            MeasurementFailure::Transport(format!(
                "the measurement process left its output streams open; teardown failed: {error}"
            )),
            observed,
        )),
    }
}

/// Builds the failure for a wait error, retaining any drain teardown detail.
fn wait_error_failure(detail: &str, collected: &Collection) -> MeasurementFailure {
    let message = match collected {
        Collection::Complete { .. } => {
            format!("cannot wait for the measurement process: {detail}")
        }
        Collection::Open {
            teardown: Ok(()), ..
        } => format!(
            "cannot wait for the measurement process: {detail}; the measurement process left its \
             output streams open"
        ),
        Collection::Open {
            teardown: Err(error),
            ..
        } => format!(
            "cannot wait for the measurement process: {detail}; the measurement process left its \
             output streams open; teardown failed: {error}"
        ),
    };
    MeasurementFailure::Transport(message)
}

/// Maps a timed-out wait, preserving an unconfirmed teardown.
fn timeout_outcome(collected: Collection) -> Result<ProcessOutput, MeasurementFailure> {
    match collected {
        Collection::Open {
            teardown: Err(error),
            ..
        } => Err(MeasurementFailure::Transport(format!(
            "cannot confirm termination after the batch timeout; teardown failed: {error}"
        ))),
        Collection::Complete { .. }
        | Collection::Open {
            teardown: Ok(()), ..
        } => Err(MeasurementFailure::Timeout {
            phase: "batch".to_owned(),
        }),
    }
}

/// Maps an interrupted run to cancellation unless teardown is unconfirmed.
///
/// A clean termination after cancellation is reported as
/// [`MeasurementFailure::Cancelled`] with the domain batch outcome already
/// observed; a failed teardown outranks it so a live child is never hidden
/// behind a clean cancellation.
fn cancellation_outcome(
    collected: Collection,
    observed_exit: Option<i32>,
) -> Result<ProcessOutput, MeasurementFailure> {
    match collected {
        Collection::Complete { .. }
        | Collection::Open {
            teardown: Ok(()), ..
        } => Err(MeasurementFailure::Cancelled {
            batch: observed_batch(observed_exit),
        }),
        Collection::Open {
            teardown: Err(error),
            ..
        } => Err(MeasurementFailure::Transport(format!(
            "cannot confirm termination after cancellation; teardown failed: {error}"
        ))),
    }
}

/// Classifies the raw observed exit status into the domain batch outcome at
/// the port boundary; raw exit codes remain adapter telemetry.
fn observed_batch(observed_exit: Option<i32>) -> BatchOutcome {
    if observed_exit.is_some_and(|status| status != 0) {
        BatchOutcome::Failed
    } else {
        BatchOutcome::Unobserved
    }
}

/// Builds the failure for a child that could not be terminated before drain.
pub(super) fn termination_failure(wait: &WaitOutcome, cleanup: &str) -> MeasurementFailure {
    let message = wait.wait_error.as_deref().map_or_else(
        || format!("cannot terminate the measurement process: {cleanup}"),
        |detail| {
            format!(
                "cannot wait for the measurement process: {detail}; cannot terminate the \
                 measurement process: {cleanup}"
            )
        },
    );
    MeasurementFailure::Transport(message)
}

#[cfg(test)]
#[path = "process_outcome_tests.rs"]
mod tests;
