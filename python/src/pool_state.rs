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
}

impl TrackedRun for CaseRun {
    fn is_finished(&self) -> bool { CaseRun::is_finished(self) }
}

/// The pool's closed flag and outstanding supervised runs.
pub(crate) struct PoolState<R = CaseRun> {
    is_closed: bool,
    runs: Vec<R>,
}

impl<R> Default for PoolState<R> {
    fn default() -> Self {
        Self {
            is_closed: false,
            runs: Vec::new(),
        }
    }
}

impl<R: TrackedRun> PoolState<R> {
    /// Registers a newly started run, pruning handles whose supervisors are
    /// already finished.
    pub(crate) fn register(&mut self, run: R) {
        self.runs.retain(|existing| !existing.is_finished());
        self.runs.push(run);
    }

    /// Marks the pool closed and returns the runs that must still be drained.
    pub(crate) fn close(&mut self) -> Vec<R> {
        self.is_closed = true;
        std::mem::take(&mut self.runs)
    }

    /// Returns the outstanding runs without changing the closed flag, for drop.
    pub(crate) fn drain(&mut self) -> Vec<R> { std::mem::take(&mut self.runs) }

    /// Reports whether the pool has been closed.
    pub(crate) fn is_closed(&self) -> bool { self.is_closed }
}

#[cfg(test)]
mod tests {
    //! Tests for closed-state rejection, registration pruning and draining.

    use std::sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    };

    use proptest::prelude::*;

    use super::{PoolState, TrackedRun};

    #[derive(Clone, Debug)]
    struct FakeRun {
        id: usize,
        finished: Arc<AtomicBool>,
    }

    impl FakeRun {
        fn new(id: usize, finished: bool) -> Self {
            Self {
                id,
                finished: Arc::new(AtomicBool::new(finished)),
            }
        }

        fn finish(&self) { self.finished.store(true, Ordering::Relaxed); }
    }

    impl TrackedRun for FakeRun {
        fn is_finished(&self) -> bool { self.finished.load(Ordering::Relaxed) }
    }

    fn ids(runs: &[FakeRun]) -> Vec<usize> { runs.iter().map(|run| run.id).collect() }

    #[test]
    fn closing_returns_an_unfinished_run_and_marks_the_pool_closed() {
        let mut state = PoolState::default();
        let run = FakeRun::new(7, false);
        state.register(run);
        assert!(!state.is_closed(), "a fresh pool must be open");
        let runs = state.close();
        assert_eq!(
            ids(&runs),
            vec![7],
            "close must return the outstanding unfinished run"
        );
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
        let runs = state.close();
        assert_eq!(
            ids(&runs),
            vec![2],
            "register must prune finished runs before adding the new run"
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
        Close,
        Drain,
    }

    fn operation() -> impl Strategy<Value = Operation> {
        prop_oneof![
            any::<bool>().prop_map(|finished| Operation::Register { finished }),
            any::<usize>().prop_map(Operation::Finish),
            Just(Operation::Close),
            Just(Operation::Drain),
        ]
    }

    proptest! {
        /// Across arbitrary operation sequences the closed flag never reverts,
        /// close and drain return every registered run not yet taken, and
        /// register keeps only unfinished runs before appending the new one.
        #[test]
        fn pool_state_tracks_arbitrary_operation_sequences(
            operations in prop::collection::vec(operation(), 0..24),
        ) {
            let mut state: PoolState<FakeRun> = PoolState::default();
            let mut expected: Vec<FakeRun> = Vec::new();
            let mut next_id = 0usize;
            let mut is_closed = false;
            for op in operations {
                match op {
                    Operation::Register { finished } => {
                        expected.retain(|run| !run.is_finished());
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
                    Operation::Close => {
                        let returned = state.close();
                        prop_assert_eq!(ids(&returned), ids(&expected));
                        expected.clear();
                        is_closed = true;
                        prop_assert!(state.is_closed());
                    }
                    Operation::Drain => {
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
            }
        }
    }
}
