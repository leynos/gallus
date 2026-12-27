//! Retention and eventual reaping of children whose teardown could not confirm
//! the reap.
//!
//! Retained children are polled by a detached retry worker. When no worker
//! start succeeds, the current detached reaper keeps polling until children
//! exit, while a synchronous fallback polls at most the grace its caller
//! grants so it cannot extend a teardown deadline.

use std::{
    process::Child,
    sync::{Mutex, PoisonError},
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
}

/// Retains children that could not be reaped; a retention worker polls them
/// until they exit so they do not remain zombies while the process lives.
pub(super) static UNREAPED: Mutex<Retained> = Mutex::new(Retained {
    children: Vec::new(),
    is_retrying: false,
});

/// Starts the named detachment retry worker thread.
pub(super) fn spawn_retry_worker(work: Box<dyn FnOnce() + Send + 'static>) -> std::io::Result<()> {
    spawn_worker("gallus-width-reap-retry", work)
}

/// Pushes an unreaped handle onto the process-wide retention list so dropping
/// the teardown failure cannot abandon it.
///
/// Previously retained children are pruned once without blocking. A retained
/// child is polled until reaped; a synchronous fallback bounds that wait to
/// its remaining teardown grace so it cannot extend the deadline.
pub(super) fn retain_unreaped_child(child: Child, wait: RetainWait) {
    retain_unreaped_with_wait(child, spawn_retry_worker, wait);
}

/// Retains the child until reaped through the given spawn seam.
#[cfg(test)]
pub(super) fn retain_unreaped_with(child: Child, spawn: ReapSpawn) {
    retain_unreaped_with_wait(child, spawn, RetainWait::UntilReaped);
}

/// Retains the child with a bounded fallback wait through the given spawn seam.
#[cfg(test)]
pub(super) fn retain_unreaped_bounded(child: Child, spawn: ReapSpawn, grace: Duration) {
    retain_unreaped_with_wait(child, spawn, RetainWait::Bounded(grace));
}

/// Retains the child and starts the retry worker through the given spawn seam.
///
/// The retention lock is held across start attempts so a concurrent retention
/// cannot observe a stale in-progress state. If every attempt is refused,
/// `wait` selects either continued polling on this detached worker, which
/// clears the active flag once the list empties, or a bounded synchronous
/// fallback that prunes for its grace, retries the worker, and otherwise
/// restores the idle state before returning so a later retention may try again.
fn retain_unreaped_with_wait(child: Child, spawn: ReapSpawn, wait: RetainWait) {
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
    drop(retained);
    match wait {
        RetainWait::UntilReaped => retry_retained(),
        RetainWait::Bounded(grace) => poll_bounded(spawn, grace),
    }
}

/// Polls retained children for at most `grace`, then makes one more bounded
/// round of worker-start attempts before warning about any unreaped child.
///
/// The synchronous fallback cannot wait past its remaining teardown deadline.
/// If no worker starts, the child stays retained and a later retention may try
/// again from a clean idle state.
fn poll_bounded(spawn: ReapSpawn, grace: Duration) {
    reap_without_worker(grace);
    let mut retained = UNREAPED.lock().unwrap_or_else(PoisonError::into_inner);
    let has_unreaped = !retained.children.is_empty();
    if has_unreaped && try_start_worker(spawn) {
        return;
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
