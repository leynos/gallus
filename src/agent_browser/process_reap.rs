//! Child teardown and deferred reaping for the bounded subprocess runner.
//!
//! The runner terminates a direct child and its process group, then waits a
//! bounded grace for the child to be reaped. A teardown that cannot confirm
//! that reap retains the [`Child`] handle and hands it to a detached reaper,
//! so unwinding or an error return never drops an unreaped handle and leaves a
//! zombie. If the reaper cannot start, or its bounded deferred wait does not
//! confirm the reap, the handle is retained instead of falling back to an
//! unbounded synchronous wait or reporting a reap that did not happen. A
//! refused reaper start is capped by the remaining teardown deadline, and
//! `process_retention.rs` polls retained children through a retry worker or a
//! persistent process-wide reaping owner until they are reaped, bounding any
//! synchronous fallback to the teardown grace.

use std::{
    fmt,
    panic::{AssertUnwindSafe, catch_unwind},
    process::Child,
    sync::{Arc, Mutex, PoisonError},
    thread,
    time::{Duration, Instant},
};

use wait_timeout::ChildExt;

pub(super) use super::process_retention::retain_unreaped_child;
#[cfg(test)]
pub(super) use super::process_retention::{
    UNREAPED,
    retain_unreaped_seams,
    retain_unreaped_with,
    retain_unreaped_without_owner,
    spawn_reaping_owner,
    spawn_retry_worker,
};
use super::trace::Clock;

/// The most a killed child may keep the wait bound before it is abandoned to
/// the deferred reaper.
pub(super) const REAP_GRACE: Duration = Duration::from_secs(2);

/// Waits a bounded grace for a killed child, reporting whether it was reaped.
///
/// `Ok(false)` means the grace expired with the child still unreaped and `Err`
/// means the wait itself failed. Both retain ownership for deferred reaping.
pub(super) type ReapWait = fn(&mut Child, Duration) -> Result<bool, String>;

/// Starts the detached reaper, reporting whether its thread was created.
pub(super) type ReapSpawn = fn(Box<dyn FnOnce() + Send + 'static>) -> std::io::Result<()>;

/// Waits for a retained child to be reaped by the detached reaper.
pub(super) type DeferredWait = fn(&mut Child) -> Result<(), String>;

/// Kills a retained child before it is reaped.
pub(super) type ReapKill = fn(&mut Child) -> std::io::Result<()>;

/// How long retention may keep polling when no retry worker can start.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum RetainWait {
    /// Keep polling on the current thread until children exit.
    UntilReaped,
    /// Poll synchronously for at most this grace to preserve a caller deadline.
    Bounded(Duration),
}

/// Retains an unreaped child and polls it as `wait` directs.
pub(super) type RetainChild = fn(Child, RetainWait);

/// The seams bounding teardown, deferred reaping and unverified retention.
#[derive(Clone, Copy)]
pub(super) struct ReapHooks {
    pub(super) wait: ReapWait,
    pub(super) spawn: ReapSpawn,
    pub(super) deferred: DeferredWait,
    pub(super) kill: ReapKill,
    pub(super) retain: RetainChild,
}

impl ReapHooks {
    /// The production seams, including the detached reaper thread and a
    /// process-wide retention list for children that cannot be reaped.
    pub(super) const fn production() -> Self {
        Self {
            wait: wait_for_reap,
            spawn: spawn_reaper,
            deferred: wait_for_deferred_reap,
            kill: kill_child,
            retain: retain_unreaped_child,
        }
    }
}

/// The production reap wait.
pub(super) fn wait_for_reap(child: &mut Child, grace: Duration) -> Result<bool, String> {
    match child.wait_timeout(grace) {
        Ok(Some(_)) => Ok(true),
        Ok(None) => Ok(false),
        Err(error) => Err(format!("cannot wait for child: {error}")),
    }
}

/// Starts a named detached worker thread and detaches its handle.
pub(super) fn spawn_worker(
    name: &str,
    work: impl FnOnce() + Send + 'static,
) -> std::io::Result<()> {
    thread::Builder::new()
        .name(name.to_owned())
        .spawn(work)
        .map(|_handle| ())
}

/// Starts the named detached reaper thread and detaches its handle.
pub(super) fn spawn_reaper(work: Box<dyn FnOnce() + Send + 'static>) -> std::io::Result<()> {
    spawn_worker("gallus-width-reap", work)
}

/// Kills a retained child without waiting for it to exit.
pub(super) fn kill_child(child: &mut Child) -> std::io::Result<()> { child.kill() }

/// Waits a bounded grace for a retained child and reports an unconfirmed reap.
///
/// The deferred wait uses the same bounded grace as the initial teardown so a
/// child that never exits cannot pin the detached reaper indefinitely; an
/// expired or failed wait returns an error, and the caller retains the handle.
pub(super) fn wait_for_deferred_reap(child: &mut Child) -> Result<(), String> {
    match child.wait_timeout(REAP_GRACE) {
        Ok(Some(_status)) => Ok(()),
        Ok(None) => Err("the deferred child was not reaped within its grace".to_owned()),
        Err(error) => Err(format!("cannot reap the deferred child: {error}")),
    }
}

/// The remaining grace before the absolute teardown deadline, capped by
/// `REAP_GRACE`.
fn remaining_grace(absolute: Instant, clock: &dyn Clock) -> Duration {
    REAP_GRACE.min(absolute.saturating_duration_since(clock.now()))
}

/// The deadline, clock and reap seams bounding one teardown.
///
/// Packed into one value so helpers share the teardown context without a
/// growing argument list.
#[derive(Clone, Copy)]
pub(super) struct Teardown<'a> {
    pub(super) absolute: Instant,
    pub(super) clock: &'a dyn Clock,
    pub(super) hooks: ReapHooks,
}

impl<'a> Teardown<'a> {
    pub(super) fn new(absolute: Instant, clock: &'a dyn Clock, hooks: ReapHooks) -> Self {
        Self {
            absolute,
            clock,
            hooks,
        }
    }
}

/// A teardown that could not confirm termination.
///
/// When the direct child could not be reaped it stays owned here, and dropping
/// the failure hands it to a detached reaper instead of abandoning the handle.
/// If the reaper thread cannot start, the synchronous fallback wait is capped
/// by the remaining teardown deadline.
pub(super) struct TeardownFailure<'a> {
    detail: String,
    unreaped: Option<Child>,
    teardown: Teardown<'a>,
}

impl<'a> TeardownFailure<'a> {
    const fn new(detail: String, unreaped: Option<Child>, teardown: Teardown<'a>) -> Self {
        Self {
            detail,
            unreaped,
            teardown,
        }
    }

    /// The human-readable teardown failure detail.
    pub(super) fn detail(&self) -> &str { &self.detail }
}

impl fmt::Display for TeardownFailure<'_> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.detail)
    }
}

impl Drop for TeardownFailure<'_> {
    fn drop(&mut self) {
        if let Some(child) = self.unreaped.take() {
            defer_reap(child, self.teardown);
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
) -> Result<Child, Box<TeardownFailure<'_>>> {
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
        let reap = remaining_grace(teardown.absolute, teardown.clock).max(Duration::from_millis(1));
        match (teardown.hooks.wait)(&mut child, reap) {
            Ok(true) => was_reaped = true,
            Ok(false) => failures.push("the child was not reaped within its grace".to_owned()),
            Err(error) => failures.push(error),
        }
    }
    if failures.is_empty() {
        Ok(child)
    } else {
        let unreaped = if was_reaped { None } else { Some(child) };
        Err(Box::new(TeardownFailure::new(
            failures.join("; "),
            unreaped,
            teardown,
        )))
    }
}

/// Hands a direct child that could not be reaped inside the grace to a
/// detached reaper, retaining ownership instead of dropping the handle.
///
/// When the reaper thread cannot start, the fallback waits only the remaining
/// grace and then retains the handle, so teardown never blocks past its
/// deadline. The remaining grace is recomputed at the wait boundary after the
/// refused start and kill, not reused from an earlier calculation.
fn defer_reap(child: Child, teardown: Teardown<'_>) {
    let hooks = teardown.hooks;
    let slot = Arc::new(Mutex::new(Some(child)));
    let worker = Arc::clone(&slot);
    if (hooks.spawn)(Box::new(move || reap_retained(&worker, hooks))).is_err() {
        reap_child(&slot, hooks, ReapRetention::fallback(), |target| {
            let grace = remaining_grace(teardown.absolute, teardown.clock);
            matches!((hooks.wait)(target, grace), Ok(true))
        });
    }
}

/// Exercises the deferred-reap fallback with injected teardown hooks.
#[cfg(test)]
pub(super) fn defer_reap_for_test(child: Child, teardown: Teardown<'_>) {
    defer_reap(child, teardown);
}

/// Kills a retained child and waits for it to be reaped.
///
/// A failed deferred wait keeps ownership in the retention seam rather than
/// reporting a reap that was not confirmed.
fn reap_retained(slot: &Mutex<Option<Child>>, hooks: ReapHooks) {
    reap_child(slot, hooks, ReapRetention::worker(), |target| {
        (hooks.deferred)(target).is_ok()
    });
}

/// The warning outcome and retention wait for an unconfirmed reap.
#[derive(Clone, Copy)]
struct ReapRetention {
    outcome: &'static str,
    wait: RetainWait,
}

impl ReapRetention {
    /// A deferred reaper that could not confirm the reap; retention keeps
    /// polling until the child exits or a retry worker starts.
    const fn worker() -> Self {
        Self {
            outcome: "wait_failed",
            wait: RetainWait::UntilReaped,
        }
    }

    /// A refused reaper start whose synchronous fallback already spent the
    /// remaining teardown deadline, so retention must not poll again.
    const fn fallback() -> Self {
        Self {
            outcome: "spawn_failed",
            wait: RetainWait::Bounded(Duration::ZERO),
        }
    }
}

/// Kills an owned child and confirms its reap through `confirms_reap`.
///
/// A reap that is not confirmed retains the handle through the seam with the
/// given warning outcome instead of dropping it or claiming a reap.
fn reap_child(
    slot: &Mutex<Option<Child>>,
    hooks: ReapHooks,
    retention: ReapRetention,
    confirms_reap: impl FnOnce(&mut Child) -> bool,
) {
    let Some(mut child) = slot.lock().unwrap_or_else(PoisonError::into_inner).take() else {
        return;
    };
    drop((hooks.kill)(&mut child));
    if !confirms_reap(&mut child) {
        warn_unconfirmed_reap(retention.outcome);
        (hooks.retain)(child, retention.wait);
    }
}

/// Emits the deferred-reap warning without letting a panicking subscriber
/// interrupt dropping a teardown failure or abandon the retained child.
pub(super) fn warn_unconfirmed_reap(outcome: &'static str) {
    drop(catch_unwind(AssertUnwindSafe(|| {
        tracing::warn!(
            category = "deferred_reap",
            outcome,
            "cannot confirm the deferred child reap; retaining the unreaped child"
        );
    })));
}

#[cfg(test)]
#[path = "process_reap_proc_support.rs"]
mod proc_support;

#[cfg(test)]
#[path = "process_reap_test_support.rs"]
mod support;

#[cfg(test)]
#[path = "process_reap_owner_tests.rs"]
mod owner_tests;

#[cfg(test)]
#[path = "process_reap_tests.rs"]
mod tests;
