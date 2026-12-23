//! Tests for wait and drain failure precedence.

use super::{Collection, WaitOutcome, resolve, termination_failure};
use crate::{
    agent_browser::process::{ProcessFailure, ProcessOutput},
    case::{BatchOutcome, MeasurementFailure},
};

fn completed(status: Option<i32>) -> WaitOutcome {
    WaitOutcome {
        status,
        is_timed_out: false,
        is_cancelled: false,
        wait_error: None,
    }
}

fn timed_out() -> WaitOutcome {
    WaitOutcome {
        status: None,
        is_timed_out: true,
        is_cancelled: false,
        wait_error: None,
    }
}

fn cancelled() -> WaitOutcome {
    WaitOutcome {
        status: None,
        is_timed_out: false,
        is_cancelled: true,
        wait_error: None,
    }
}

fn wait_error(detail: &str) -> WaitOutcome {
    WaitOutcome {
        status: None,
        is_timed_out: false,
        is_cancelled: false,
        wait_error: Some(detail.to_owned()),
    }
}

fn process_failure(outcome: Result<ProcessOutput, ProcessFailure>) -> ProcessFailure {
    let Err(failure) = outcome else {
        panic!("expected a process failure: {outcome:?}");
    };
    failure
}

#[test]
fn a_timed_out_wait_with_successful_teardown_stays_a_timeout() {
    let failure = process_failure(resolve(
        timed_out(),
        Collection::Open {
            teardown: Ok(()),
            cancelled: false,
        },
    ));
    assert!(
        matches!(
            failure.failure(),
            MeasurementFailure::Timeout { phase } if phase == "batch"
        ),
        "a clean teardown after timeout must preserve the timeout: {failure:?}"
    );
}

#[test]
fn a_timed_out_wait_with_failed_teardown_reports_the_teardown_failure() {
    let failure = process_failure(resolve(
        timed_out(),
        Collection::Open {
            teardown: Err("kill denied".to_owned()),
            cancelled: false,
        },
    ));
    assert!(
        matches!(
            failure.failure(),
            MeasurementFailure::Transport(detail)
                if detail.contains("teardown") && detail.contains("kill denied")
        ),
        "an unconfirmed teardown must outrank the timeout: {failure:?}"
    );
}

#[test]
fn a_cancelled_wait_with_successful_teardown_is_cancelled() {
    let failure = process_failure(resolve(
        cancelled(),
        Collection::Open {
            teardown: Ok(()),
            cancelled: false,
        },
    ));
    assert!(
        matches!(failure.failure(), MeasurementFailure::Cancelled { .. }),
        "a clean teardown after cancellation must report cancellation: {failure:?}"
    );
}

#[test]
fn cancellation_during_collection_reports_a_failed_batch_for_a_nonzero_exit() {
    let failure = process_failure(resolve(
        completed(Some(7)),
        Collection::Open {
            teardown: Ok(()),
            cancelled: true,
        },
    ));
    assert!(
        matches!(
            failure.failure(),
            MeasurementFailure::Cancelled {
                batch: BatchOutcome::Failed
            }
        ),
        "cancellation after a non-zero exit must report a failed batch: {failure:?}"
    );
    assert_eq!(
        failure.observed_batch(),
        BatchOutcome::Failed,
        "the process failure must retain the observed failed batch: {failure:?}"
    );
}

#[test]
fn cancellation_during_collection_keeps_a_zero_exit_unobserved() {
    let failure = process_failure(resolve(
        completed(Some(0)),
        Collection::Open {
            teardown: Ok(()),
            cancelled: true,
        },
    ));
    assert!(
        matches!(
            failure.failure(),
            MeasurementFailure::Cancelled {
                batch: BatchOutcome::Unobserved
            }
        ),
        "a zero exit before cancellation must not complete or fail the batch: {failure:?}"
    );
}

#[test]
fn cancellation_before_an_observed_exit_keeps_the_batch_unobserved() {
    let failure = process_failure(resolve(
        cancelled(),
        Collection::Open {
            teardown: Ok(()),
            cancelled: true,
        },
    ));
    assert!(
        matches!(
            failure.failure(),
            MeasurementFailure::Cancelled {
                batch: BatchOutcome::Unobserved
            }
        ),
        "cancellation before any observed exit must keep the batch unobserved: {failure:?}"
    );
}

#[test]
fn a_cancelled_wait_with_failed_teardown_reports_the_teardown_failure() {
    let failure = process_failure(resolve(
        cancelled(),
        Collection::Open {
            teardown: Err("kill denied".to_owned()),
            cancelled: false,
        },
    ));
    assert!(
        matches!(
            failure.failure(),
            MeasurementFailure::Transport(detail)
                if detail.contains("cancellation") && detail.contains("kill denied")
        ),
        "an unconfirmed teardown must outrank cancellation: {failure:?}"
    );
}

#[test]
fn a_wait_error_retains_collection_teardown_details() {
    let failure = process_failure(resolve(
        wait_error("wait failed"),
        Collection::Open {
            teardown: Err("kill denied".to_owned()),
            cancelled: false,
        },
    ));
    assert!(
        matches!(
            failure.failure(),
            MeasurementFailure::Transport(detail)
                if detail.contains("wait failed") && detail.contains("kill denied")
        ),
        "the wait error must retain the collection teardown detail: {failure:?}"
    );
}

#[test]
fn a_wait_error_with_clean_collection_reports_the_wait_error() {
    let failure = process_failure(resolve(
        wait_error("wait failed"),
        Collection::Complete {
            stdout: Vec::new(),
            is_truncated: false,
        },
    ));
    assert!(
        matches!(
            failure.failure(),
            MeasurementFailure::Transport(detail) if detail.contains("wait failed")
        ),
        "a wait error with a complete drain must stay a transport failure: {failure:?}"
    );
}

#[test]
fn a_completed_wait_with_open_streams_is_a_transport_failure() {
    let failure = process_failure(resolve(
        completed(Some(0)),
        Collection::Open {
            teardown: Ok(()),
            cancelled: false,
        },
    ));
    assert!(
        matches!(
            failure.failure(),
            MeasurementFailure::Transport(detail) if detail.contains("output streams")
        ),
        "open streams after a completed child are a transport failure: {failure:?}"
    );
    assert_eq!(
        failure.observed_batch(),
        BatchOutcome::Unobserved,
        "a zero exit with open streams must keep the batch unobserved: {failure:?}"
    );
}

#[test]
fn a_nonzero_exit_with_open_streams_preserves_the_failed_batch() {
    let failure = process_failure(resolve(
        completed(Some(7)),
        Collection::Open {
            teardown: Ok(()),
            cancelled: false,
        },
    ));
    assert!(
        matches!(
            failure.failure(),
            MeasurementFailure::Transport(detail) if detail.contains("output streams")
        ),
        "open streams after a non-zero exit remain a transport failure: {failure:?}"
    );
    assert_eq!(
        failure.observed_batch(),
        BatchOutcome::Failed,
        "the observed non-zero exit must be retained when collection fails: {failure:?}"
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
