//! Child teardown and deferred reaping for the bounded subprocess runner.
//!
//! The runner terminates a direct child and its process group, then waits a
//! bounded grace for the child to be reaped. A teardown that cannot confirm
//! that reap retains the [`Child`] handle and hands it to a detached reaper,
//! so unwinding or an error return never drops an unreaped handle and leaves a
//! zombie. If the reaper cannot start, or its bounded deferred wait does not
//! confirm the reap, the handle is retained instead of falling back to an
//! unbounded synchronous wait or reporting a reap that did not happen. A
//! refused reaper start is capped by the remaining teardown deadline, and a
//! retention worker retries retained children until they are reaped.

use std::{
    fmt,
    panic::{AssertUnwindSafe, catch_unwind},
    process::Child,
    sync::{Arc, Mutex, PoisonError},
    thread,
    time::{Duration, Instant},
};

use wait_timeout::ChildExt;

use super::trace::Clock;

/// The most a killed child may keep the wait bound before it is abandoned to
/// the deferred reaper.
pub(super) const REAP_GRACE: Duration = Duration::from_secs(2);

/// How often the retention worker checks retained children for exit.
const RETRY_INTERVAL: Duration = Duration::from_millis(50);

/// The bounded attempts to start the retention worker while holding the
/// retention lock, so a refused start does not wait for another retention.
const RETRY_WORKER_ATTEMPTS: usize = 3;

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

/// Retains an unreaped child when no reaper could confirm its reap.
pub(super) type RetainChild = fn(Child);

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

/// Unreaped children retained for eventual reaping and the retrier state.
struct Retained {
    children: Vec<Child>,
    is_retrying: bool,
}

/// Retains children that could not be reaped; a retention worker polls them
/// until they exit so they do not remain zombies while the process lives.
static UNREAPED: Mutex<Retained> = Mutex::new(Retained {
    children: Vec::new(),
    is_retrying: false,
});

/// The production reap wait.
pub(super) fn wait_for_reap(child: &mut Child, grace: Duration) -> Result<bool, String> {
    match child.wait_timeout(grace) {
        Ok(Some(_)) => Ok(true),
        Ok(None) => Ok(false),
        Err(error) => Err(format!("cannot wait for child: {error}")),
    }
}

/// Starts a named detached worker thread and detaches its handle.
fn spawn_worker(name: &str, work: impl FnOnce() + Send + 'static) -> std::io::Result<()> {
    thread::Builder::new()
        .name(name.to_owned())
        .spawn(work)
        .map(|_handle| ())
}

/// Starts the named detached reaper thread and detaches its handle.
pub(super) fn spawn_reaper(work: Box<dyn FnOnce() + Send + 'static>) -> std::io::Result<()> {
    spawn_worker("gallus-width-reap", work)
}

/// Starts the named detachment retry worker thread.
fn spawn_retry_worker(work: Box<dyn FnOnce() + Send + 'static>) -> std::io::Result<()> {
    spawn_worker("gallus-width-reap-retry", work)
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

/// Pushes an unreaped handle onto the process-wide retention list so dropping
/// the teardown failure cannot abandon it.
///
/// Previously retained children are polled once without blocking first, so a
/// handle whose child has since exited is collected and the list does not grow
/// unboundedly while unkillable children stay retained. The retry worker starts
/// on the first retained child, with bounded immediate retries if its thread
/// cannot start, and polls until the list is empty, so a child that exits later
/// is reaped without another retention event.
pub(super) fn retain_unreaped_child(child: Child) {
    retain_unreaped_with(child, spawn_retry_worker);
}

/// Retains the child and starts the retry worker through the given spawn seam.
///
/// The retention lock is held across the worker start attempts, so a
/// concurrent retention cannot observe a stale in-progress state and leave its
/// child without a worker. A transient refusal recovers within this call
/// through the bounded immediate attempts. If the OS refuses every attempt,
/// any child that has already exited is reaped synchronously and the remaining
/// handles stay retained for the next retention; no other child is lost.
fn retain_unreaped_with(child: Child, spawn: ReapSpawn) {
    let mut retained = UNREAPED.lock().unwrap_or_else(PoisonError::into_inner);
    retained.children.retain_mut(is_still_unreaped);
    retained.children.push(child);
    if retained.is_retrying {
        return;
    }
    let mut started = false;
    for _ in 0..RETRY_WORKER_ATTEMPTS {
        if spawn(Box::new(retry_retained)).is_ok() {
            started = true;
            break;
        }
    }
    retained.is_retrying = started;
    if !started {
        retained.children.retain_mut(is_still_unreaped);
    }
    let has_unreaped = !retained.children.is_empty();
    drop(retained);
    if !started && has_unreaped {
        warn_unconfirmed_reap("retry_spawn_failed");
    }
}

/// Polls retained children until they exit and the list is empty.
fn retry_retained() {
    loop {
        let has_unreaped = {
            let mut retained = UNREAPED.lock().unwrap_or_else(PoisonError::into_inner);
            retained.children.retain_mut(is_still_unreaped);
            if retained.children.is_empty() {
                retained.is_retrying = false;
            }
            !retained.children.is_empty()
        };
        if !has_unreaped {
            return;
        }
        thread::sleep(RETRY_INTERVAL);
    }
}

/// Reports whether a retained child is still unreaped, collecting an exited
/// one on the way.
fn is_still_unreaped(entry: &mut Child) -> bool { !matches!(entry.try_wait(), Ok(Some(_))) }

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
        reap_child(&slot, hooks, "spawn_failed", |target| {
            let grace = remaining_grace(teardown.absolute, teardown.clock);
            matches!((hooks.wait)(target, grace), Ok(true))
        });
    }
}

/// Kills a retained child and waits for it to be reaped.
///
/// A failed deferred wait keeps ownership in the retention seam rather than
/// reporting a reap that was not confirmed.
fn reap_retained(slot: &Mutex<Option<Child>>, hooks: ReapHooks) {
    reap_child(slot, hooks, "wait_failed", |target| {
        (hooks.deferred)(target).is_ok()
    });
}

/// Kills an owned child and confirms its reap through `confirms_reap`.
///
/// A reap that is not confirmed retains the handle through the seam with the
/// given warning outcome instead of dropping it or claiming a reap.
fn reap_child(
    slot: &Mutex<Option<Child>>,
    hooks: ReapHooks,
    outcome: &'static str,
    confirms_reap: impl FnOnce(&mut Child) -> bool,
) {
    let Some(mut child) = slot.lock().unwrap_or_else(PoisonError::into_inner).take() else {
        return;
    };
    drop((hooks.kill)(&mut child));
    if !confirms_reap(&mut child) {
        warn_unconfirmed_reap(outcome);
        (hooks.retain)(child);
    }
}

/// Emits the deferred-reap warning without letting a panicking subscriber
/// interrupt dropping a teardown failure or abandon the retained child.
fn warn_unconfirmed_reap(outcome: &'static str) {
    drop(catch_unwind(AssertUnwindSafe(|| {
        tracing::warn!(
            category = "deferred_reap",
            outcome,
            "cannot confirm the deferred child reap; retaining the unreaped child"
        );
    })));
}

#[cfg(test)]
#[path = "process_reap_test_support.rs"]
mod support;

#[cfg(test)]
#[path = "process_reap_tests.rs"]
mod tests;
