//! Lifecycle state and outstanding-run tracking for the Python pool.
//!
//! `BrowserViewPool` hands each case to a native supervisor and records the
//! run handle here. Closing the pool must reject new cases and wait for every
//! outstanding supervisor to finish its verified cleanup before an owned
//! scratch root is removed; keeping that state behind one mutex makes the
//! closed check and run registration atomic.

use gallus_core::agent_browser::CaseRun;

/// A supervised run handle tracked by [`PoolState`].
pub(crate) trait TrackedRun: Clone {
    /// Reports whether the run's supervisor has finished cleanup.
    fn is_finished(&self) -> bool;

    /// Returns the cleanup failure when a finished run's ownership was not
    /// verified.
    fn unverified_cleanup(&self) -> Option<String>;
}

impl TrackedRun for CaseRun {
    fn is_finished(&self) -> bool { CaseRun::is_finished(self) }

    fn unverified_cleanup(&self) -> Option<String> {
        if !CaseRun::has_unverified_cleanup(self) {
            return None;
        }
        let outcome = self.wait_completed();
        Some(outcome.cleanup.map_or_else(
            || "browser cleanup was not verified".to_owned(),
            |failure| failure.to_string(),
        ))
    }
}

/// The pool's closed flag, outstanding supervised runs and any recorded
/// unverified cleanup.
pub(crate) struct PoolState<R = CaseRun> {
    is_closed: bool,
    runs: Vec<R>,
    unverified_cleanup: Option<String>,
}

impl<R> Default for PoolState<R> {
    fn default() -> Self {
        Self {
            is_closed: false,
            runs: Vec::new(),
            unverified_cleanup: None,
        }
    }
}

impl<R: TrackedRun> PoolState<R> {
    /// Registers a newly started run, pruning handles whose supervisors are
    /// already finished and preserving any unverified cleanup they reported.
    pub(crate) fn register(&mut self, run: R) {
        self.absorb_finished();
        self.runs.push(run);
    }

    /// Removes finished runs, retaining the first unverified cleanup detail.
    fn absorb_finished(&mut self) {
        let runs = std::mem::take(&mut self.runs);
        let mut retained = Vec::with_capacity(runs.len());
        let mut unverified = None;
        for run in runs {
            if !run.is_finished() {
                retained.push(run);
                continue;
            }
            if unverified.is_none()
                && let Some(detail) = run.unverified_cleanup()
            {
                unverified = Some(detail);
            }
        }
        self.runs = retained;
        if let Some(detail) = unverified {
            self.record_unverified_cleanup(detail);
        }
    }

    /// Marks the pool closed and returns the outstanding runs to wait for.
    ///
    /// The state keeps its handles until [`Self::complete_close`] runs so an
    /// unwind in the close telemetry or wait path cannot lose ownership of a
    /// pending supervisor. A retry therefore sees the same unfinished runs.
    pub(crate) fn begin_close(&mut self) -> Vec<R> {
        self.is_closed = true;
        self.absorb_finished();
        self.runs.clone()
    }

    /// Releases the retained run handles after a close wait has completed.
    ///
    /// Any unverified cleanup discovered by the wait is recorded separately;
    /// this clears only the handles whose supervisors are no longer pending.
    pub(crate) fn complete_close(&mut self) { self.runs.clear(); }

    /// Returns the outstanding runs without changing the closed flag, for drop.
    pub(crate) fn drain(&mut self) -> Vec<R> {
        self.absorb_finished();
        std::mem::take(&mut self.runs)
    }

    /// Clones the outstanding run handles without changing pool state.
    #[cfg(test)]
    pub(crate) fn retained_runs(&self) -> Vec<R> { self.runs.clone() }

    /// Retains the first unverified cleanup detail across pruning and repeated
    /// close calls.
    pub(crate) fn record_unverified_cleanup(&mut self, detail: String) {
        if self.unverified_cleanup.is_none() {
            self.unverified_cleanup = Some(detail);
        }
    }

    /// Returns the retained unverified cleanup detail, when one was recorded.
    pub(crate) fn unverified_cleanup(&self) -> Option<&str> { self.unverified_cleanup.as_deref() }

    /// Reports whether the pool has been closed.
    pub(crate) fn is_closed(&self) -> bool { self.is_closed }
}

#[cfg(test)]
mod tests {
    //! Tests for closed-state rejection, registration pruning, draining and
    //! retention of unverified cleanup records.

    use std::sync::{
        Arc,
        Mutex,
        atomic::{AtomicBool, Ordering},
    };

    use proptest::prelude::*;

    use super::{PoolState, TrackedRun};

    #[derive(Clone, Debug)]
    struct FakeRun {
        id: usize,
        finished: Arc<AtomicBool>,
        unverified: Arc<Mutex<Option<String>>>,
    }

    impl FakeRun {
        fn new(id: usize, finished: bool) -> Self {
            Self {
                id,
                finished: Arc::new(AtomicBool::new(finished)),
                unverified: Arc::new(Mutex::new(None)),
            }
        }

        fn finish(&self) { self.finished.store(true, Ordering::Relaxed); }

        fn mark_unverified(&self) {
            if let Ok(mut detail) = self.unverified.lock() {
                *detail = Some(format!("unverified-{}", self.id));
            }
        }
    }

    impl TrackedRun for FakeRun {
        fn is_finished(&self) -> bool { self.finished.load(Ordering::Relaxed) }

        fn unverified_cleanup(&self) -> Option<String> {
            if !self.is_finished() {
                return None;
            }
            self.unverified
                .lock()
                .ok()
                .and_then(|detail| detail.clone())
        }
    }

    fn ids(runs: &[FakeRun]) -> Vec<usize> { runs.iter().map(|run| run.id).collect() }

    fn absorb_expected(runs: &mut Vec<FakeRun>, recorded: &mut Option<String>) {
        let mut retained = Vec::with_capacity(runs.len());
        for run in runs.drain(..) {
            if !run.is_finished() {
                retained.push(run);
                continue;
            }
            if recorded.is_none()
                && let Some(detail) = run.unverified_cleanup()
            {
                *recorded = Some(detail);
            }
        }
        *runs = retained;
    }

    #[test]
    fn closing_returns_an_unfinished_run_and_marks_the_pool_closed() {
        let mut state = PoolState::default();
        state.register(FakeRun::new(7, false));
        assert!(!state.is_closed(), "a fresh pool must be open");
        assert_eq!(
            ids(&state.begin_close()),
            vec![7],
            "close must return the run"
        );
        assert_eq!(
            ids(&state.begin_close()),
            vec![7],
            "begin_close must retain pending handles until completion"
        );
        state.complete_close();
        assert!(state.begin_close().is_empty(), "completion must clear runs");
        assert!(state.is_closed(), "closing must reject later checks");
    }

    #[test]
    fn register_prunes_finished_runs_before_adding() {
        let mut state = PoolState::default();
        let finished = FakeRun::new(1, false);
        finished.finish();
        let unfinished = FakeRun::new(2, false);
        state.register(finished);
        state.register(unfinished);
        let runs = state.begin_close();
        assert_eq!(
            ids(&runs),
            vec![2],
            "register must prune finished runs before adding the new run"
        );
        state.complete_close();
    }

    #[test]
    fn register_preserves_unverified_cleanup_across_repeated_close() {
        let mut state = PoolState::default();
        let finished = FakeRun::new(2, false);
        finished.finish();
        finished.mark_unverified();
        state.register(finished);
        state.register(FakeRun::new(1, false));
        assert_eq!(
            state.unverified_cleanup(),
            Some("unverified-2"),
            "pruning a finished run must retain its unverified cleanup record"
        );
        let first = state.begin_close();
        assert_eq!(
            ids(&first),
            vec![1],
            "close must still return the unfinished run"
        );
        state.complete_close();
        assert!(
            state.begin_close().is_empty(),
            "a repeated close must have no remaining runs"
        );
        assert_eq!(
            state.unverified_cleanup(),
            Some("unverified-2"),
            "a repeated close must keep the unverified cleanup record"
        );
    }

    #[test]
    fn close_and_drain_record_unverified_cleanup_of_finished_runs() {
        let mut state = PoolState::default();
        let finished = FakeRun::new(4, false);
        finished.finish();
        finished.mark_unverified();
        state.register(finished);
        assert!(
            state.begin_close().is_empty(),
            "a finished run must be absorbed by close"
        );
        state.complete_close();
        assert_eq!(
            state.unverified_cleanup(),
            Some("unverified-4"),
            "close must record a finished run's unverified cleanup"
        );

        let mut state = PoolState::default();
        let finished = FakeRun::new(5, false);
        finished.finish();
        finished.mark_unverified();
        state.register(finished);
        assert!(
            state.drain().is_empty(),
            "a finished run must be absorbed by drain"
        );
        assert_eq!(
            state.unverified_cleanup(),
            Some("unverified-5"),
            "drain must record a finished run's unverified cleanup"
        );
    }

    #[test]
    fn drain_returns_outstanding_runs_but_leaves_the_pool_open() {
        let mut state = PoolState::default();
        state.register(FakeRun::new(3, false));
        let runs = state.drain();
        assert_eq!(ids(&runs), vec![3], "drain must return outstanding runs");
        assert!(
            !state.is_closed(),
            "draining for drop must not mark the pool closed"
        );
        assert!(
            state.drain().is_empty(),
            "a second drain must see no remaining runs"
        );
    }

    #[derive(Clone, Debug)]
    enum Operation {
        Register { finished: bool },
        Finish(usize),
        MarkUnverified(usize),
        Close,
        Drain,
    }

    fn operation() -> impl Strategy<Value = Operation> {
        prop_oneof![
            any::<bool>().prop_map(|finished| Operation::Register { finished }),
            any::<usize>().prop_map(Operation::Finish),
            any::<usize>().prop_map(Operation::MarkUnverified),
            Just(Operation::Close),
            Just(Operation::Drain),
        ]
    }

    proptest! {
        /// Across arbitrary operation sequences the closed flag never reverts,
        /// close and drain return every registered run not yet taken, register
        /// keeps only unfinished runs before appending the new one, and any
        /// unverified cleanup record survives pruning, close and drain.
        #[test]
        fn pool_state_tracks_arbitrary_operation_sequences(
            operations in prop::collection::vec(operation(), 0..24),
        ) {
            let mut state: PoolState<FakeRun> = PoolState::default();
            let mut expected: Vec<FakeRun> = Vec::new();
            let mut recorded_unverified: Option<String> = None;
            let mut next_id = 0usize;
            let mut is_closed = false;
            for op in operations {
                match op {
                    Operation::Register { finished } => {
                        absorb_expected(&mut expected, &mut recorded_unverified);
                        let run = FakeRun::new(next_id, finished);
                        next_id += 1;
                        expected.push(run.clone());
                        state.register(run);
                    }
                    Operation::Finish(index) => {
                        if !expected.is_empty() {
                            expected[index % expected.len()].finish();
                        }
                    }
                    Operation::MarkUnverified(index) => {
                        if !expected.is_empty() {
                            expected[index % expected.len()].mark_unverified();
                        }
                    }
                    Operation::Close => {
                        absorb_expected(&mut expected, &mut recorded_unverified);
                        let returned = state.begin_close();
                        prop_assert_eq!(ids(&returned), ids(&expected));
                        prop_assert_eq!(ids(&state.begin_close()), ids(&expected));
                        state.complete_close();
                        expected.clear();
                        is_closed = true;
                        prop_assert!(state.is_closed());
                    }
                    Operation::Drain => {
                        absorb_expected(&mut expected, &mut recorded_unverified);
                        let returned = state.drain();
                        prop_assert_eq!(ids(&returned), ids(&expected));
                        expected.clear();
                    }
                }
                prop_assert_eq!(
                    state.is_closed(),
                    is_closed,
                    "the closed flag must never revert to open"
                );
                prop_assert_eq!(
                    state.unverified_cleanup(),
                    recorded_unverified.as_deref(),
                    "unverified cleanup records must survive pruning and draining"
                );
            }
        }
    }
}
