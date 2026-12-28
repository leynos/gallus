//! Pre-spawn deadline and cancellation checks for the bounded subprocess runner.
//!
//! The launch helper validates the resolved deadline and cancellation both
//! before and immediately before spawning, then returns the spawned child with
//! the absolute deadline and budget that bound its waits.

use std::{
    process::Child,
    time::{Duration, Instant},
};

use super::{
    process::{
        ProcessFailure,
        ProcessSpec,
        build_command,
        expired_launch_failure,
        is_cancelled,
        spawn_failure,
    },
    process_retention::ensure_reaping_owner,
    trace::Clock,
};

/// A spawned child and the absolute deadline and budget that bound it.
pub(super) struct Launch {
    pub(super) started: Instant,
    pub(super) deadline: Instant,
    pub(super) budget: Duration,
    pub(super) child: Child,
}

/// Validates the launch deadline and cancellation immediately before spawning.
///
/// An exhausted allowance or a cancellation observed at launch rejects the
/// command before a child exists, so a delayed supervisor cannot spawn new
/// measurement work after expiry or interruption. The pre-spawn recheck means
/// a request or expiry that arrived during deadline resolution, command
/// encoding or scheduling still prevents a new measurement child from
/// starting. Scheduling and `spawn()` are not atomic, so a small interval
/// between this check and the OS spawn remains unavoidable; the documented
/// boundary is that no child is started once the runner has observed the
/// expiry.
pub(super) fn launch(spec: &ProcessSpec, clock: &dyn Clock) -> Result<Launch, ProcessFailure> {
    launch_with_owner(spec, clock, ensure_reaping_owner)
}

/// Rejects a launch if an independent reaping owner cannot be established.
fn launch_with_owner(
    spec: &ProcessSpec,
    clock: &dyn Clock,
    ensure_owner: impl FnOnce() -> std::io::Result<()>,
) -> Result<Launch, ProcessFailure> {
    let started = clock.now();
    let (deadline, budget) = spec.deadline.resolve(started);
    if budget.is_zero() || is_cancelled(spec) {
        return Err(ProcessFailure::before_launch(expired_launch_failure(spec)));
    }
    ensure_owner().map_err(|error| {
        ProcessFailure::before_launch(crate::case::MeasurementFailure::Transport(format!(
            "cannot start the child reaping owner: {error}"
        )))
    })?;
    let mut command = build_command(spec);
    if is_cancelled(spec) || clock.now() >= deadline {
        return Err(ProcessFailure::before_launch(expired_launch_failure(spec)));
    }
    let child = command
        .spawn()
        .map_err(|error| ProcessFailure::before_launch(spawn_failure(spec, &error)))?;
    Ok(Launch {
        started,
        deadline,
        budget,
        child,
    })
}

#[cfg(test)]
#[path = "process_launch_tests.rs"]
mod tests;
