//! Child teardown and deferred reaping for the bounded subprocess runner.
//!
//! The runner terminates a direct child and its process group, then waits a
//! bounded grace for the child to be reaped. A teardown that cannot confirm
//! that reap retains the [`Child`] handle and hands it to a detached reaper,
//! so unwinding or an error return never drops an unreaped handle and leaves a
//! zombie.

use std::{
    fmt,
    process::Child,
    sync::{Arc, Mutex},
    thread,
    time::{Duration, Instant},
};

use wait_timeout::ChildExt;

use super::trace::Clock;

/// The most a killed child may keep the wait bound before it is abandoned to
/// the deferred reaper.
pub(super) const REAP_GRACE: Duration = Duration::from_secs(2);

/// Waits a bounded grace for a killed child, reporting whether it was reaped.
///
/// `Ok(false)` means the grace expired with the child still unreaped and `Err`
/// means the wait itself failed. Both retain ownership for deferred reaping.
pub(super) type ReapWait = fn(&mut Child, Duration) -> Result<bool, String>;

/// The production reap wait.
pub(super) fn wait_for_reap(child: &mut Child, grace: Duration) -> Result<bool, String> {
    match child.wait_timeout(grace) {
        Ok(Some(_)) => Ok(true),
        Ok(None) => Ok(false),
        Err(error) => Err(format!("cannot wait for child: {error}")),
    }
}

/// The deadline, clock and reap wait bounding one teardown.
///
/// Packed into one value so helpers share the teardown context without a
/// growing argument list.
#[derive(Clone, Copy)]
pub(super) struct Teardown<'a> {
    pub(super) absolute: Instant,
    pub(super) clock: &'a dyn Clock,
    pub(super) reap_wait: ReapWait,
}

impl<'a> Teardown<'a> {
    pub(super) fn new(absolute: Instant, clock: &'a dyn Clock, reap_wait: ReapWait) -> Self {
        Self {
            absolute,
            clock,
            reap_wait,
        }
    }
}

/// A teardown that could not confirm termination.
///
/// When the direct child could not be reaped it stays owned here, and dropping
/// the failure hands it to a detached reaper instead of abandoning the handle.
pub(super) struct TeardownFailure {
    detail: String,
    unreaped: Option<Child>,
}

impl TeardownFailure {
    const fn new(detail: String, unreaped: Option<Child>) -> Self { Self { detail, unreaped } }

    /// The human-readable teardown failure detail.
    pub(super) fn detail(&self) -> &str { &self.detail }
}

impl fmt::Display for TeardownFailure {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.detail)
    }
}

impl Drop for TeardownFailure {
    fn drop(&mut self) {
        if let Some(child) = self.unreaped.take() {
            defer_reap(child);
        }
    }
}

/// Terminates the child and its group, returning the reaped child on success.
///
/// The reap wait is capped by the absolute deadline so it does not add a fresh
/// grace past the run's budget. The synchronous termination commands and
/// `child.kill` have no interruptible form and can start after or overrun the
/// deadline (the accepted residual in issue #25). A child already reaped by
/// the wait still has its process group signalled so lingering descendants
/// release the output pipes.
pub(super) fn terminate(
    mut child: Child,
    teardown: Teardown<'_>,
) -> Result<Child, TeardownFailure> {
    let mut failures = Vec::new();
    let is_reaped = child.try_wait().ok().flatten().is_some();
    let mut was_reaped = is_reaped;
    // The subprocess runner owns this direct group signal because it signals
    // the process group it just spawned, rather than a table-scanned survivor;
    // the adapter's ProcessTable seam remains for ownership scans.
    #[cfg(unix)]
    if let Err(error) = super::termination::kill_group(child.id()) {
        failures.push(error);
    }
    if !is_reaped {
        if let Err(error) = child.kill() {
            failures.push(format!("cannot kill child: {error}"));
        }
        let reap = REAP_GRACE.min(
            teardown
                .absolute
                .saturating_duration_since(teardown.clock.now()),
        );
        match (teardown.reap_wait)(&mut child, reap.max(Duration::from_millis(1))) {
            Ok(true) => was_reaped = true,
            Ok(false) => failures.push("the child was not reaped within its grace".to_owned()),
            Err(error) => failures.push(error),
        }
    }
    if failures.is_empty() {
        Ok(child)
    } else {
        let unreaped = if was_reaped { None } else { Some(child) };
        Err(TeardownFailure::new(failures.join("; "), unreaped))
    }
}

/// Hands a direct child that could not be reaped inside the grace to a
/// detached reaper, retaining ownership instead of dropping the handle.
fn defer_reap(child: Child) {
    let slot = Arc::new(Mutex::new(Some(child)));
    let worker = Arc::clone(&slot);
    let spawned = thread::Builder::new()
        .name("gallus-width-reap".to_owned())
        .spawn(move || reap_retained(&worker));
    if spawned.is_err() {
        // A refused thread start must not drop the handle: retain ownership on
        // the failing thread and reap synchronously as a last resort.
        reap_retained(&slot);
    }
}

/// Kills a retained child and waits for it to be reaped.
fn reap_retained(slot: &Mutex<Option<Child>>) {
    let mut retained = slot.lock().ok().and_then(|mut guard| guard.take());
    if let Some(target) = retained.as_mut() {
        drop(target.kill());
        drop(target.wait());
    }
}

#[cfg(test)]
#[path = "process_reap_tests.rs"]
mod tests;
