//! Property tests for the staged batch outcome aggregator.

use proptest::prelude::*;

use super::BatchProgress;
use crate::case::BatchOutcome;

/// Builds a progress value from an arbitrary sequence of stage observations.
fn observe_all(stages: &[(Option<i32>, bool)]) -> BatchProgress {
    let mut progress = BatchProgress::new();
    for (status, succeeded) in stages {
        progress.observe(*status, *succeeded);
    }
    progress
}

proptest! {
    /// Across arbitrary stage sequences, `Completed` requires at least one
    /// stage and every stage succeeding with exit code zero; any non-zero
    /// exit is `Failed`; every other sequence is `Unobserved`.
    #[test]
    fn batch_progress_aggregates_arbitrary_stage_sequences(
        stages in prop::collection::vec((prop::option::of(-2i32..=2i32), any::<bool>()), 0..8),
    ) {
        let progress = observe_all(&stages);
        let saw_nonzero = stages
            .iter()
            .any(|(status, _)| matches!(status, Some(code) if *code != 0));
        let all_succeeded = !stages.is_empty()
            && stages
                .iter()
                .all(|(status, succeeded)| *succeeded && *status == Some(0));
        let expected = if saw_nonzero {
            BatchOutcome::Failed
        } else if all_succeeded {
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

/// A stage that did not complete never yields `Completed`, and a prior
/// non-zero exit still keeps the aggregate and interim outcomes `Failed`.
#[test]
fn mark_failed_keeps_completion_impossible() {
    let mut progress = BatchProgress::new();
    progress.observe(Some(0), true);
    progress.mark_failed();
    assert_eq!(
        progress.outcome(),
        BatchOutcome::Unobserved,
        "a failed stage without an exit code must not complete the batch"
    );
    let mut observed = BatchProgress::new();
    observed.observe(Some(7), false);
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
