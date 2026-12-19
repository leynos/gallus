//! Classification of process wait and output-drain outcomes.
//!
//! The runner keeps waiting, reaping and draining under one deadline. This
//! module turns those observations into a failure precedence that never hides
//! an unconfirmed teardown behind a timeout or a wait error.

use std::process::ExitStatus;

use super::process::ProcessOutput;
use crate::case::MeasurementFailure;

/// The outcome of waiting for the child to exit.
pub(super) struct WaitOutcome {
    status: Option<i32>,
    is_timed_out: bool,
    wait_error: Option<String>,
}

impl WaitOutcome {
    /// Classifies the wait result.
    pub(super) fn classify(wait: std::io::Result<Option<ExitStatus>>) -> Self {
        match wait {
            Ok(Some(status)) => Self {
                status: status.code(),
                is_timed_out: false,
                wait_error: None,
            },
            Ok(None) => Self {
                status: None,
                is_timed_out: true,
                wait_error: None,
            },
            Err(error) => Self {
                status: None,
                is_timed_out: false,
                wait_error: Some(error.to_string()),
            },
        }
    }

    /// Whether the child must be terminated before its streams are read.
    pub(super) const fn is_unsettled(&self) -> bool {
        self.is_timed_out || self.wait_error.is_some()
    }
}

/// The result of draining the child's output streams.
pub(super) enum Collection {
    /// Both streams closed within the drain deadline.
    Complete { stdout: Vec<u8>, is_truncated: bool },
    /// The drain deadline elapsed; teardown reports whether termination was
    /// confirmed.
    Open { teardown: Result<(), String> },
}

/// Combines the wait and collection observations with failure precedence.
pub(super) fn resolve(
    wait: WaitOutcome,
    collected: Collection,
) -> Result<ProcessOutput, MeasurementFailure> {
    if let Some(detail) = wait.wait_error {
        let message = match &collected {
            Collection::Complete { .. } => {
                format!("cannot wait for the measurement process: {detail}")
            }
            Collection::Open { teardown: Ok(()) } => format!(
                "cannot wait for the measurement process: {detail}; the measurement process left \
                 its output streams open"
            ),
            Collection::Open {
                teardown: Err(error),
            } => format!(
                "cannot wait for the measurement process: {detail}; the measurement process left \
                 its output streams open; teardown failed: {error}"
            ),
        };
        return Err(MeasurementFailure::Transport(message));
    }
    if wait.is_timed_out {
        return match collected {
            Collection::Open {
                teardown: Err(error),
            } => Err(MeasurementFailure::Transport(format!(
                "cannot confirm termination after the batch timeout; teardown failed: {error}"
            ))),
            Collection::Complete { .. } | Collection::Open { teardown: Ok(()) } => {
                Err(MeasurementFailure::Timeout {
                    phase: "batch".to_owned(),
                })
            }
        };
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
        Collection::Open { teardown: Ok(()) } => Err(MeasurementFailure::Transport(
            "the measurement process left its output streams open".to_owned(),
        )),
        Collection::Open {
            teardown: Err(error),
        } => Err(MeasurementFailure::Transport(format!(
            "the measurement process left its output streams open; teardown failed: {error}"
        ))),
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
mod tests {
    //! Tests for wait and drain failure precedence.

    use super::{Collection, WaitOutcome, resolve, termination_failure};
    use crate::case::MeasurementFailure;

    fn completed(status: Option<i32>) -> WaitOutcome {
        WaitOutcome {
            status,
            is_timed_out: false,
            wait_error: None,
        }
    }

    fn timed_out() -> WaitOutcome {
        WaitOutcome {
            status: None,
            is_timed_out: true,
            wait_error: None,
        }
    }

    fn wait_error(detail: &str) -> WaitOutcome {
        WaitOutcome {
            status: None,
            is_timed_out: false,
            wait_error: Some(detail.to_owned()),
        }
    }

    #[test]
    fn a_timed_out_wait_with_successful_teardown_stays_a_timeout() {
        let outcome = resolve(timed_out(), Collection::Open { teardown: Ok(()) });
        assert!(
            matches!(
                outcome,
                Err(MeasurementFailure::Timeout { ref phase }) if phase == "batch"
            ),
            "a clean teardown after timeout must preserve the timeout: {outcome:?}"
        );
    }

    #[test]
    fn a_timed_out_wait_with_failed_teardown_reports_the_teardown_failure() {
        let outcome = resolve(
            timed_out(),
            Collection::Open {
                teardown: Err("kill denied".to_owned()),
            },
        );
        assert!(
            matches!(
                outcome,
                Err(MeasurementFailure::Transport(ref detail))
                    if detail.contains("teardown") && detail.contains("kill denied")
            ),
            "an unconfirmed teardown must outrank the timeout: {outcome:?}"
        );
    }

    #[test]
    fn a_wait_error_retains_collection_teardown_details() {
        let outcome = resolve(
            wait_error("wait failed"),
            Collection::Open {
                teardown: Err("kill denied".to_owned()),
            },
        );
        assert!(
            matches!(
                outcome,
                Err(MeasurementFailure::Transport(ref detail))
                    if detail.contains("wait failed") && detail.contains("kill denied")
            ),
            "the wait error must retain the collection teardown detail: {outcome:?}"
        );
    }

    #[test]
    fn a_wait_error_with_clean_collection_reports_the_wait_error() {
        let outcome = resolve(
            wait_error("wait failed"),
            Collection::Complete {
                stdout: Vec::new(),
                is_truncated: false,
            },
        );
        assert!(
            matches!(
                outcome,
                Err(MeasurementFailure::Transport(ref detail))
                    if detail.contains("wait failed")
            ),
            "a wait error with a complete drain must stay a transport failure: {outcome:?}"
        );
    }

    #[test]
    fn a_completed_wait_with_open_streams_is_a_transport_failure() {
        let outcome = resolve(completed(Some(0)), Collection::Open { teardown: Ok(()) });
        assert!(
            matches!(
                outcome,
                Err(MeasurementFailure::Transport(ref detail))
                    if detail.contains("output streams")
            ),
            "open streams after a completed child are a transport failure: {outcome:?}"
        );
    }

    #[test]
    fn a_completed_wait_returns_the_collected_output() {
        let outcome = resolve(
            completed(Some(3)),
            Collection::Complete {
                stdout: b"ok".to_vec(),
                is_truncated: false,
            },
        );
        let output = outcome.expect("a completed drain must return the output");
        assert_eq!(output.status, Some(3), "the exit status must be retained");
        assert_eq!(output.stdout, b"ok", "stdout must be returned");
    }

    #[test]
    fn an_initial_termination_failure_retains_a_wait_error() {
        let failure = termination_failure(&wait_error("wait failed"), "kill denied");
        let message = failure.to_string();
        assert!(
            message.contains("wait failed") && message.contains("kill denied"),
            "the termination failure must retain the wait error: {message}"
        );
    }
}
