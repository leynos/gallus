//! Bounded wait and stream polling with cancellation observation.
//!
//! The subprocess runner splits its waits into short slices so a cancellation
//! request is observed promptly without sacrificing the absolute deadline.

use std::{
    process::Child,
    sync::mpsc,
    time::{Duration, Instant},
};

use wait_timeout::ChildExt;

use super::{process_outcome::WaitOutcome, trace::Clock};
use crate::case::CancellationToken;

/// The wait and drain poll slice, bounding cancellation latency.
pub(crate) const CANCEL_POLL: Duration = Duration::from_millis(25);

/// Waits for the child in bounded slices so cancellation is observed promptly.
///
/// `deadline` is the absolute end of the wait allowance, so spawn or setup
/// delay cannot grant a fresh budget. A cancellation observed during the wait
/// returns an interrupted outcome that the caller turns into `Cancelled` after
/// confirmed teardown.
pub(super) fn wait_for_child(
    child: &mut Child,
    deadline: Option<Instant>,
    cancellation: Option<&CancellationToken>,
    clock: &dyn Clock,
) -> WaitOutcome {
    loop {
        let remaining = deadline.map_or(Duration::MAX, |limit| {
            limit.saturating_duration_since(clock.now())
        });
        if remaining.is_zero() {
            let is_cancelled = cancellation.is_some_and(CancellationToken::is_cancelled);
            return WaitOutcome::classify(Ok(None), is_cancelled);
        }
        let slice = remaining.min(CANCEL_POLL);
        match child.wait_timeout(slice) {
            Ok(Some(status)) => return WaitOutcome::classify(Ok(Some(status)), false),
            Ok(None) => {
                if cancellation.is_some_and(CancellationToken::is_cancelled) {
                    return WaitOutcome::classify(Ok(None), true);
                }
            }
            Err(error) => return WaitOutcome::classify(Err(error), false),
        }
    }
}

/// Waits for the standard-input writer to report whether it handed the whole
/// input to the child, bounded by the absolute `deadline` and cancellation.
pub(super) fn wait_for_handoff(
    receiver: &mpsc::Receiver<bool>,
    deadline: Option<Instant>,
    cancellation: Option<&CancellationToken>,
    clock: &dyn Clock,
) -> bool {
    loop {
        if cancellation.is_some_and(CancellationToken::is_cancelled) {
            return false;
        }
        let remaining = deadline.map_or(Duration::MAX, |limit| {
            limit.saturating_duration_since(clock.now())
        });
        if remaining.is_zero() {
            return false;
        }
        match receiver.recv_timeout(remaining.min(CANCEL_POLL)) {
            Ok(handed) => return handed,
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => return false,
        }
    }
}

/// Receives one stream result in bounded slices until the deadline or a
/// cancellation request.
pub(super) fn receive_stream(
    receiver: &mpsc::Receiver<(bool, Vec<u8>, bool)>,
    deadline: Instant,
    cancellation: Option<&CancellationToken>,
    clock: &dyn Clock,
) -> Option<(bool, Vec<u8>, bool)> {
    loop {
        if cancellation.is_some_and(CancellationToken::is_cancelled) {
            return None;
        }
        let remaining = deadline.saturating_duration_since(clock.now());
        if remaining.is_zero() {
            return None;
        }
        let slice = remaining.min(CANCEL_POLL);
        match receiver.recv_timeout(slice) {
            Ok(message) => return Some(message),
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => return None,
        }
    }
}

#[cfg(test)]
mod tests {
    //! Tests for cancellation classification when the wait budget is exhausted.

    use std::process::{Child, Command, Stdio};

    use super::{
        super::process_outcome::{Collection, resolve},
        wait_for_child,
    };
    use crate::{
        agent_browser::trace::{Clock, SystemClock},
        case::{CancellationToken, MeasurementFailure},
    };

    /// Kills and reaps a sleeping child even when an assertion unwinds.
    struct ChildGuard(Child);

    impl ChildGuard {
        fn sleeping() -> Self {
            let child = Command::new("/bin/sh")
                .args(["-c", "exec sleep 30"])
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
                .expect("the sleeping child should start");
            Self(child)
        }
    }

    impl Drop for ChildGuard {
        fn drop(&mut self) {
            let _killed = self.0.kill();
            let _reaped = self.0.wait();
        }
    }

    /// Resolves a zero-budget wait for a live child under an optional token.
    fn zero_budget_outcome(token: Option<&CancellationToken>) -> Option<MeasurementFailure> {
        let mut child = ChildGuard::sleeping();
        let deadline = Some(SystemClock.now());
        let wait = wait_for_child(&mut child.0, deadline, token, &SystemClock);
        resolve(
            wait,
            Collection::Complete {
                stdout: Vec::new(),
                is_truncated: false,
            },
        )
        .err()
        .map(super::super::process::ProcessFailure::into_failure)
    }

    #[test]
    fn an_exhausted_uncancelled_wait_remains_a_timeout() {
        let outcome = zero_budget_outcome(None);
        assert!(
            matches!(
                &outcome,
                Some(MeasurementFailure::Timeout { phase }) if phase == "batch"
            ),
            "an exhausted wait without cancellation must remain a timeout: {outcome:?}"
        );
    }

    #[test]
    fn cancellation_is_preserved_when_the_wait_budget_is_exhausted() {
        let token = CancellationToken::new();
        token.cancel();
        let outcome = zero_budget_outcome(Some(&token));
        assert!(
            matches!(&outcome, Some(MeasurementFailure::Cancelled { .. })),
            "cancellation must outrank a zero-budget timeout: {outcome:?}"
        );
    }
}
