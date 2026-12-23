//! Lifecycle state and outstanding-run tracking for the Python pool.
//!
//! `BrowserViewPool` hands each case to a native supervisor and records the
//! run handle here. Closing the pool must reject new cases and wait for every
//! outstanding supervisor to finish its verified cleanup before an owned
//! scratch root is removed; keeping that state behind one mutex makes the
//! closed check and run registration atomic.

use gallus_core::agent_browser::CaseRun;

/// The pool's closed flag and outstanding supervised runs.
#[derive(Default)]
pub(crate) struct PoolState {
    is_closed: bool,
    runs: Vec<CaseRun>,
}

impl PoolState {
    /// Registers a newly started run, pruning handles whose supervisors are
    /// already finished.
    pub(crate) fn register(&mut self, run: CaseRun) {
        self.runs.retain(|existing| !existing.is_finished());
        self.runs.push(run);
    }

    /// Marks the pool closed and returns the runs that must still be drained.
    pub(crate) fn close(&mut self) -> Vec<CaseRun> {
        self.is_closed = true;
        std::mem::take(&mut self.runs)
    }

    /// Returns the outstanding runs without changing the closed flag, for drop.
    pub(crate) fn drain(&mut self) -> Vec<CaseRun> { std::mem::take(&mut self.runs) }

    /// Reports whether the pool has been closed.
    pub(crate) fn is_closed(&self) -> bool { self.is_closed }
}

#[cfg(test)]
mod tests {
    //! Tests for closed-state rejection and empty drain behaviour.

    use super::PoolState;

    #[test]
    fn closing_marks_the_pool_closed_and_drains_runs() {
        let mut state = PoolState::default();
        assert!(!state.is_closed(), "a fresh pool must be open");
        let runs = state.close();
        assert!(runs.is_empty(), "a fresh pool has no outstanding runs");
        assert!(state.is_closed(), "closing must reject later checks");
        assert!(
            state.drain().is_empty(),
            "a closed pool has nothing left to drain"
        );
    }
}
