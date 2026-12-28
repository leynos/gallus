//! Retention and eventual reaping of children whose teardown could not confirm
//! the reap.
//!
//! Retained children are polled by a detached retry worker. When no retry
//! worker start succeeds, a process-wide reaping owner is started or woken and
//! keeps polling across later retentions until the list empties, so a bounded
//! fallback can return without extending its caller's teardown deadline. Only
//! when the reaping owner itself cannot start does a synchronous fallback poll
//! at most the grace its caller grants.

use std::{
    process::Child,
    sync::{Condvar, Mutex, PoisonError},
    thread,
    time::{Duration, Instant},
};

use super::process_reap::{ReapSpawn, RetainWait, spawn_worker, warn_unconfirmed_reap};

/// How often the retention worker checks retained children for exit.
const RETRY_INTERVAL: Duration = Duration::from_millis(50);

/// The retry-worker start attempts made while holding the retention lock.
const RETRY_WORKER_ATTEMPTS: usize = 3;

/// Unreaped children retained for eventual reaping and the retrier state.
pub(super) struct Retained {
    pub(super) children: Vec<Child>,
    pub(super) is_retrying: bool,
    pub(super) owner_active: bool,
}

/// Retains children that could not be reaped; a retention worker polls them
/// until they exit so they do not remain zombies while the process lives.
pub(super) static UNREAPED: Mutex<Retained> = Mutex::new(Retained {
    children: Vec::new(),
    is_retrying: false,
    owner_active: false,
});

/// Whether the process-wide reaping owner thread has been started.
static REAPING_OWNER_STARTED: Mutex<bool> = Mutex::new(false);

/// Wakes the reaping owner when a child is handed to it.
static REAPING_OWNER_WAKE: Condvar = Condvar::new();

/// Starts the named detachment retry worker thread.
pub(super) fn spawn_retry_worker(work: Box<dyn FnOnce() + Send + 'static>) -> std::io::Result<()> {
    spawn_worker("gallus-width-reap-retry", work)
}

/// Starts the process-wide reaping owner thread.
pub(super) fn spawn_reaping_owner(work: Box<dyn FnOnce() + Send + 'static>) -> std::io::Result<()> {
    spawn_worker("gallus-width-reap-owner", work)
}

/// Establishes an independent reaping owner before any child can be launched.
pub(super) fn ensure_reaping_owner() -> std::io::Result<()> {
    let mut started = REAPING_OWNER_STARTED
        .lock()
        .unwrap_or_else(PoisonError::into_inner);
    if !*started {
        spawn_reaping_owner(Box::new(reaping_owner))?;
        *started = true;
    }
    Ok(())
}

/// Pushes an unreaped handle onto the process-wide retention list so dropping
/// the teardown failure cannot abandon it.
///
/// Previously retained children are pruned once without blocking. A retained
/// child is polled until reaped; a synchronous fallback bounds that wait to
/// its remaining teardown grace so it cannot extend the deadline.
pub(super) fn retain_unreaped_child(child: Child, wait: RetainWait) {
    retain_unreaped_with_wait(child, spawn_retry_worker, Some(spawn_reaping_owner), wait);
}

/// Retains the child until reaped through the given spawn seam.
#[cfg(test)]
pub(super) fn retain_unreaped_with(child: Child, spawn: ReapSpawn) {
    retain_unreaped_with_wait(
        child,
        spawn,
        Some(spawn_reaping_owner),
        RetainWait::UntilReaped,
    );
}

/// Retains the child without the reaping owner, exercising the synchronous
/// fallback that preserves the caller's deadline.
#[cfg(test)]
pub(super) fn retain_unreaped_without_owner(child: Child, spawn: ReapSpawn, wait: RetainWait) {
    retain_unreaped_with_wait(child, spawn, None, wait);
}

/// Retains the child with explicit retry-worker and reaping-owner seams.
#[cfg(test)]
pub(super) fn retain_unreaped_seams(
    child: Child,
    spawn: ReapSpawn,
    owner: ReapSpawn,
    wait: RetainWait,
) {
    retain_unreaped_with_wait(child, spawn, Some(owner), wait);
}

/// Retains the child and hands it to whichever poller can own it.
///
/// The retention lock is held across start attempts so a concurrent retention
/// cannot observe a stale in-progress state. A refused retry-worker start
/// wakes or starts the process-wide reaping owner, which continues polling
/// until the list empties; only if that owner is unavailable does `wait`
/// select continued polling on this detached worker or a bounded synchronous
/// fallback that cannot extend the caller's teardown deadline.
fn retain_unreaped_with_wait(
    child: Child,
    spawn: ReapSpawn,
    owner: Option<ReapSpawn>,
    wait: RetainWait,
) {
    let mut retained = UNREAPED.lock().unwrap_or_else(PoisonError::into_inner);
    retained.children.retain_mut(is_still_unreaped);
    retained.children.push(child);
    if retained.is_retrying {
        return;
    }
    retained.is_retrying = true;
    if try_start_worker(spawn) {
        return;
    }
    if start_owner_for_retained(owner, &mut retained) {
        return;
    }
    drop(retained);
    match wait {
        RetainWait::UntilReaped => retry_retained(),
        RetainWait::Bounded(grace) => poll_bounded(spawn, owner, grace),
    }
}

/// Hands the retained list to the reaping owner, starting it once if needed.
///
/// The caller holds the retention lock so the owner cannot miss the retained
/// child between checking the list and waiting.
fn start_owner_for_retained(owner: Option<ReapSpawn>, retained: &mut Retained) -> bool {
    let Some(spawn_owner) = owner else {
        return false;
    };
    let mut started = REAPING_OWNER_STARTED
        .lock()
        .unwrap_or_else(PoisonError::into_inner);
    if *started || spawn_owner(Box::new(reaping_owner)).is_ok() {
        *started = true;
        retained.owner_active = true;
        REAPING_OWNER_WAKE.notify_all();
        return true;
    }
    false
}

/// Owns retained children until they exit, then sleeps until another child is
/// handed over.
fn reaping_owner() {
    loop {
        let has_unreaped = prune_retained_after_owner_sleep();
        if has_unreaped {
            thread::sleep(RETRY_INTERVAL);
        } else {
            wait_for_owned_child();
        }
    }
}

/// Prunes retained children while the owner is active and reports whether any
/// remain. Once the list empties, the owner returns to waiting for a new
/// handoff so it does not touch children owned by another poller.
fn prune_retained_after_owner_sleep() -> bool {
    let mut retained = UNREAPED.lock().unwrap_or_else(PoisonError::into_inner);
    if !retained.owner_active {
        return false;
    }
    retained.children.retain_mut(is_still_unreaped);
    if retained.children.is_empty() {
        retained.is_retrying = false;
        retained.owner_active = false;
        false
    } else {
        true
    }
}

/// Waits until a retained child is handed to the reaping owner.
fn wait_for_owned_child() {
    let mut retained = UNREAPED.lock().unwrap_or_else(PoisonError::into_inner);
    while !retained.owner_active || retained.children.is_empty() {
        retained = REAPING_OWNER_WAKE
            .wait(retained)
            .unwrap_or_else(PoisonError::into_inner);
    }
}

/// Polls retained children for at most `grace`, then retries worker and owner
/// starts before warning about any unreaped child.
///
/// The synchronous fallback cannot wait past its remaining teardown deadline.
/// If no poller starts, the child stays retained in the idle state.
fn poll_bounded(spawn: ReapSpawn, owner: Option<ReapSpawn>, grace: Duration) {
    reap_without_worker(grace);
    let mut retained = UNREAPED.lock().unwrap_or_else(PoisonError::into_inner);
    let has_unreaped = !retained.children.is_empty();
    if has_unreaped {
        if try_start_worker(spawn) {
            return;
        }
        if start_owner_for_retained(owner, &mut retained) {
            return;
        }
    }
    retained.is_retrying = false;
    drop(retained);
    if has_unreaped {
        warn_unconfirmed_reap("retry_spawn_failed");
    }
}

/// Makes the bounded immediate attempts to start the retry worker.
fn try_start_worker(spawn: ReapSpawn) -> bool {
    for _ in 0..RETRY_WORKER_ATTEMPTS {
        if spawn(Box::new(retry_retained)).is_ok() {
            return true;
        }
    }
    false
}

/// Polls retained children for at most `grace`; zero grace still prunes once
/// without sleeping.
fn reap_without_worker(grace: Duration) {
    let deadline = Instant::now() + grace;
    loop {
        if prune_retained() || Instant::now() >= deadline {
            return;
        }
        thread::sleep(RETRY_INTERVAL);
    }
}

/// Prunes exited retained children and reports whether the list is empty.
fn prune_retained() -> bool {
    let mut retained = UNREAPED.lock().unwrap_or_else(PoisonError::into_inner);
    retained.children.retain_mut(is_still_unreaped);
    retained.children.is_empty()
}

/// Polls retained children until they exit and the list is empty.
fn retry_retained() {
    loop {
        let has_unreaped = {
            let mut retained = UNREAPED.lock().unwrap_or_else(PoisonError::into_inner);
            if retained.owner_active {
                return;
            }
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
