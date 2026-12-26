//! Property tests for the staged batch outcome aggregator.

use proptest::prelude::*;

use super::super::progress::BatchProgress;
use crate::case::{BatchOutcome, MeasurementFailure};

/// Builds a progress value from arbitrary stage observations and optional
/// probe validation.
fn observe_all(stages: &[(Option<i32>, bool)], probe_validated: bool) -> BatchProgress {
    let mut progress = BatchProgress::new();
    for (status, succeeded) in stages {
        progress.observe(*status, *succeeded);
    }
    if probe_validated {
        progress.mark_probe_validated();
    }
    progress
}

proptest! {
    /// Across arbitrary stage sequences, `Completed` requires a validated
    /// probe, at least one stage, and every stage succeeding with exit code
    /// zero; any non-zero exit is `Failed`; every other sequence is
    /// `Unobserved`.
    #[test]
    fn batch_progress_aggregates_arbitrary_stage_sequences(
        stages in prop::collection::vec((prop::option::of(-2i32..=2i32), any::<bool>()), 0..8),
        probe_validated in any::<bool>(),
    ) {
        let progress = observe_all(&stages, probe_validated);
        let saw_nonzero = stages
            .iter()
            .any(|(status, _)| matches!(status, Some(code) if *code != 0));
        let all_succeeded = !stages.is_empty()
            && stages
                .iter()
                .all(|(status, succeeded)| *succeeded && *status == Some(0));
        let expected = if saw_nonzero {
            BatchOutcome::Failed
        } else if probe_validated && all_succeeded {
            BatchOutcome::Completed
        } else {
            BatchOutcome::Unobserved
        };
        prop_assert_eq!(
            progress.outcome(),
            expected,
            "the aggregate outcome must follow the stage observations: {:?}",
            stages
        );
        let expected_interim = if saw_nonzero {
            BatchOutcome::Failed
        } else {
            BatchOutcome::Unobserved
        };
        prop_assert_eq!(
            progress.interim_outcome(),
            expected_interim,
            "an interim outcome can be Failed or Unobserved but never Completed: {:?}",
            stages
        );
    }
}

/// A successful stage without probe validation stays `Unobserved`; a later
/// failed stage or non-zero exit never yields `Completed`.
#[test]
fn completion_requires_a_validated_probe_and_successful_stages() {
    let mut progress = BatchProgress::new();
    progress.observe(Some(0), true);
    assert_eq!(
        progress.outcome(),
        BatchOutcome::Unobserved,
        "a successful stage without a validated probe must not complete the batch"
    );
    progress.mark_probe_validated();
    assert_eq!(
        progress.outcome(),
        BatchOutcome::Completed,
        "a validated probe with every stage successful completes the batch"
    );
    progress.mark_failed();
    assert_eq!(
        progress.outcome(),
        BatchOutcome::Unobserved,
        "a failed stage after probe validation must not complete the batch"
    );
    let mut observed = BatchProgress::new();
    observed.observe(Some(7), false);
    observed.mark_probe_validated();
    observed.mark_failed();
    assert_eq!(
        observed.outcome(),
        BatchOutcome::Failed,
        "an observed non-zero exit remains Failed after a later failure"
    );
    assert_eq!(
        observed.interim_outcome(),
        BatchOutcome::Failed,
        "an observed non-zero exit remains Failed in the interim outcome"
    );
}

/// A failure carrying an observed failed batch, whether through cancellation
/// or output-collection failure, keeps the aggregate `Failed`; a failure with
/// no observed non-zero exit stays `Unobserved`.
#[test]
fn a_failure_with_an_observed_failed_batch_keeps_the_batch_failed() {
    let mut cancelled_failed = BatchProgress::new();
    cancelled_failed.record_failure(
        &MeasurementFailure::Cancelled {
            batch: BatchOutcome::Failed,
        },
        BatchOutcome::Unobserved,
    );
    assert_eq!(
        cancelled_failed.interim_outcome(),
        BatchOutcome::Failed,
        "a cancellation carrying a failed batch must remain Failed"
    );
    let mut cancelled_unobserved = BatchProgress::new();
    cancelled_unobserved.record_failure(
        &MeasurementFailure::Cancelled {
            batch: BatchOutcome::Unobserved,
        },
        BatchOutcome::Unobserved,
    );
    assert_eq!(
        cancelled_unobserved.outcome(),
        BatchOutcome::Unobserved,
        "a cancellation without a failed batch must stay Unobserved"
    );
    let mut transport_failed = BatchProgress::new();
    transport_failed.record_failure(
        &MeasurementFailure::Transport("output streams remained open".to_owned()),
        BatchOutcome::Failed,
    );
    assert_eq!(
        transport_failed.outcome(),
        BatchOutcome::Failed,
        "an observed non-zero exit must remain Failed when collection fails"
    );
    let mut transport_unobserved = BatchProgress::new();
    transport_unobserved.record_failure(
        &MeasurementFailure::Transport("output streams remained open".to_owned()),
        BatchOutcome::Unobserved,
    );
    assert_eq!(
        transport_unobserved.outcome(),
        BatchOutcome::Unobserved,
        "a transport failure without an observed non-zero exit must stay Unobserved"
    );
}
