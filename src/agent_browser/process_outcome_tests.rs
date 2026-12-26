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
    let failure = open_failure(timed_out(), Ok(()), false);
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
    let failure = open_failure(timed_out(), Err("kill denied".to_owned()), false);
    assert_transport_contains(&failure, &["teardown", "kill denied"]);
}

#[test]
fn a_cancelled_wait_with_successful_teardown_is_cancelled() {
    let failure = open_failure(cancelled(), Ok(()), false);
    assert!(
        matches!(failure.failure(), MeasurementFailure::Cancelled { .. }),
        "a clean teardown after cancellation must report cancellation: {failure:?}"
    );
}

#[test]
fn cancellation_during_collection_reports_a_failed_batch_for_a_nonzero_exit() {
    let failure = open_failure(completed(Some(7)), Ok(()), true);
    assert_cancelled_batch(&failure, BatchOutcome::Failed);
    assert_eq!(
        failure.observed_batch(),
        BatchOutcome::Failed,
        "the process failure must retain the observed failed batch: {failure:?}"
    );
}

#[test]
fn cancellation_during_collection_keeps_a_zero_exit_unobserved() {
    let failure = open_failure(completed(Some(0)), Ok(()), true);
    assert_cancelled_batch(&failure, BatchOutcome::Unobserved);
}

#[test]
fn cancellation_before_an_observed_exit_keeps_the_batch_unobserved() {
    let failure = open_failure(cancelled(), Ok(()), true);
    assert_cancelled_batch(&failure, BatchOutcome::Unobserved);
}

#[test]
fn a_cancelled_wait_with_failed_teardown_reports_the_teardown_failure() {
    let failure = open_failure(cancelled(), Err("kill denied".to_owned()), false);
    assert_transport_contains(&failure, &["cancellation", "kill denied"]);
}

#[test]
fn a_wait_error_retains_collection_teardown_details() {
    let failure = open_failure(
        wait_error("wait failed"),
        Err("kill denied".to_owned()),
        false,
    );
    assert_transport_contains(&failure, &["wait failed", "kill denied"]);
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
    assert_transport_contains(&failure, &["wait failed"]);
}

#[test]
fn a_completed_wait_with_open_streams_is_a_transport_failure() {
    let failure = open_failure(completed(Some(0)), Ok(()), false);
    assert_transport_contains(&failure, &["output streams"]);
    assert_eq!(
        failure.observed_batch(),
        BatchOutcome::Unobserved,
        "a zero exit with open streams must keep the batch unobserved: {failure:?}"
    );
}

#[test]
fn a_nonzero_exit_with_open_streams_preserves_the_failed_batch() {
    let failure = open_failure(completed(Some(7)), Ok(()), false);
    assert_transport_contains(&failure, &["output streams"]);
    assert_eq!(
        failure.observed_batch(),
        BatchOutcome::Failed,
        "the observed non-zero exit must be retained when collection fails: {failure:?}"
    );
}

/// Resolves an open-collection failure with the supplied teardown and cancel state.
fn open_failure(
    wait: WaitOutcome,
    teardown: Result<(), String>,
    cancelled: bool,
) -> ProcessFailure {
    process_failure(resolve(
        wait,
        Collection::Open {
            teardown,
            cancelled,
        },
    ))
}

/// Asserts a failure is a transport error mentioning every expected detail.
fn assert_transport_contains(failure: &ProcessFailure, needles: &[&str]) {
    let MeasurementFailure::Transport(detail) = failure.failure() else {
        panic!("expected a transport failure, got {failure:?}");
    };
    assert!(
        needles.iter().all(|needle| detail.contains(needle)),
        "the transport detail must contain {needles:?}: {detail}"
    );
}

/// Asserts a failure reports cancellation with the expected observed batch.
fn assert_cancelled_batch(failure: &ProcessFailure, expected: BatchOutcome) {
    assert!(
        matches!(
            failure.failure(),
            MeasurementFailure::Cancelled { batch } if *batch == expected
        ),
        "cancellation must report the expected batch {expected:?}: {failure:?}"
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
