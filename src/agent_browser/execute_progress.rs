//! Aggregate progress for the staged browser measurement.
//!
//! The progress value tracks observed stage exits and probe validation so an
//! interim publication never claims completion and an observed non-zero exit
//! stays `Failed` even when cancellation later stops collection. Keeping it
//! separate from stage execution lets its combinatorial invariants stay small
//! and property-testable.

use crate::case::{BatchOutcome, MeasurementFailure};

/// Tracks the observed exit status across stages so the aggregate outcome is
/// completed only after the whole sequence succeeds.
pub(super) struct BatchProgress {
    saw_stage: bool,
    observed_nonzero: Option<i32>,
    all_succeeded: bool,
    probe_validated: bool,
}

impl BatchProgress {
    pub(super) const fn new() -> Self {
        Self {
            saw_stage: false,
            observed_nonzero: None,
            all_succeeded: true,
            probe_validated: false,
        }
    }

    pub(super) fn observe(&mut self, status: Option<i32>, succeeded: bool) {
        self.saw_stage = true;
        if let Some(code) = status
            && code != 0
        {
            self.observed_nonzero = Some(code);
        }
        self.all_succeeded = self.all_succeeded && succeeded && status == Some(0);
    }

    /// Records a stage that did not complete, such as a cancellation or a
    /// process error, without an observed exit status.
    pub(super) const fn mark_failed(&mut self) {
        self.saw_stage = true;
        self.all_succeeded = false;
        self.probe_validated = false;
    }

    /// Records a failed stage, retaining any non-zero exit status observed
    /// before cancellation stopped output collection.
    pub(super) fn record_failure(&mut self, failure: &MeasurementFailure) {
        if let Some(status) = failure.observed_nonzero_exit() {
            self.observe(Some(status), false);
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
        if self.observed_nonzero.is_some() {
            BatchOutcome::Failed
        } else {
            BatchOutcome::Unobserved
        }
    }

    pub(super) const fn outcome(&self) -> BatchOutcome {
        if self.observed_nonzero.is_some() {
            BatchOutcome::Failed
        } else if self.is_complete() {
            BatchOutcome::Completed
        } else {
            BatchOutcome::Unobserved
        }
    }

    /// Reports whether every stage succeeded and the probe validated.
    const fn is_complete(&self) -> bool {
        self.probe_validated && self.saw_stage && self.all_succeeded
    }
}

#[cfg(test)]
#[path = "execute_tests.rs"]
mod tests;
