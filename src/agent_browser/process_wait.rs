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
/// A cancellation observed during the wait returns an interrupted outcome that
/// the caller turns into `Cancelled` after confirmed teardown.
pub(super) fn wait_for_child(
    child: &mut Child,
    budget: Duration,
    cancellation: Option<&CancellationToken>,
    clock: &dyn Clock,
) -> WaitOutcome {
    let deadline = clock.now().checked_add(budget);
    loop {
        let remaining = deadline.map_or(Duration::MAX, |limit| {
            limit.saturating_duration_since(clock.now())
        });
        if remaining.is_zero() {
            return WaitOutcome::classify(Ok(None), false);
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
/// input to the child, bounded by `budget` and cancellation.
pub(super) fn wait_for_handoff(
    receiver: &mpsc::Receiver<bool>,
    budget: Duration,
    cancellation: Option<&CancellationToken>,
    clock: &dyn Clock,
) -> bool {
    let deadline = clock.now().checked_add(budget);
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
