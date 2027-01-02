//! Aggregate progress for the staged browser measurement.
//!
//! The progress value tracks observed stage exits and probe validation so an
//! interim publication never claims completion and an observed non-zero exit
//! stays `Failed` even when cancellation later stops collection. Keeping it
//! separate from stage execution lets its combinatorial invariants stay small
//! and property-testable.

use crate::case::{BatchOutcome, MeasurementFailure};

/// The aggregate stage state observed so far.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum StageState {
    /// No stage has been observed.
    Unseen,
    /// Every observed stage succeeded with a zero exit.
    Succeeded,
    /// A stage failed without a non-zero exit being observed.
    Failed,
    /// A non-zero exit was observed before any later failure.
    ObservedFailure,
}

/// Tracks the observed stage outcomes so the aggregate outcome is completed
/// only after the whole sequence succeeds.
pub(super) struct BatchProgress {
    stages: StageState,
    probe_validated: bool,
}

impl BatchProgress {
    pub(super) const fn new() -> Self {
        Self {
            stages: StageState::Unseen,
            probe_validated: false,
        }
    }

    pub(super) fn observe(&mut self, status: Option<i32>, succeeded: bool) {
        let observed_failure = matches!(status, Some(code) if code != 0);
        let stage_succeeded = succeeded && status == Some(0);
        self.stages = match (self.stages, observed_failure, stage_succeeded) {
            (StageState::ObservedFailure, ..) | (_, true, _) => StageState::ObservedFailure,
            (StageState::Failed, ..) | (_, _, false) => StageState::Failed,
            (StageState::Unseen | StageState::Succeeded, _, true) => StageState::Succeeded,
        };
    }

    /// Records a stage that did not complete, such as a cancellation or a
    /// process error, without an observed exit status.
    pub(super) const fn mark_failed(&mut self) {
        if !matches!(self.stages, StageState::ObservedFailure) {
            self.stages = StageState::Failed;
        }
        self.probe_validated = false;
    }

    /// Records a failed stage or failure, retaining a batch that was already
    /// observed failed before output collection failed or cancellation stopped
    /// collection.
    pub(super) const fn record_failure(
        &mut self,
        failure: &MeasurementFailure,
        observed_batch: BatchOutcome,
    ) {
        if matches!(observed_batch, BatchOutcome::Failed)
            || matches!(
                failure,
                MeasurementFailure::Cancelled {
                    batch: BatchOutcome::Failed
                }
            )
        {
            self.stages = StageState::ObservedFailure;
        } else {
            self.mark_failed();
        }
    }

    /// Records that the probe rows formed a validated measurement.
    pub(super) const fn mark_probe_validated(&mut self) { self.probe_validated = true; }

    /// Returns the outcome that may be published before the probe stage has
    /// finished. Only an observed non-zero exit is final at this point; a
    /// sequence whose later stages are still pending or were cancelled reads
    /// as unobserved rather than completed.
    pub(super) const fn interim_outcome(&self) -> BatchOutcome {
        if matches!(self.stages, StageState::ObservedFailure) {
            BatchOutcome::Failed
        } else {
            BatchOutcome::Unobserved
        }
    }

    pub(super) const fn outcome(&self) -> BatchOutcome {
        match self.stages {
            StageState::ObservedFailure => BatchOutcome::Failed,
            StageState::Succeeded if self.probe_validated => BatchOutcome::Completed,
            StageState::Unseen | StageState::Succeeded | StageState::Failed => {
                BatchOutcome::Unobserved
            }
        }
    }
}

#[cfg(test)]
#[path = "execute_tests.rs"]
mod tests;
