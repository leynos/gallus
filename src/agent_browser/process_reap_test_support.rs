//! Deterministic child and reap seams shared by the teardown regressions.
//!
//! The retained-child registry, bounded wait grants, refused-spawn and
//! retry-worker start stubs, and the stepping clock live here so the teardown
//! regressions stay within the module size limit while injecting the same
//! deterministic seams.

use std::{
    process::{Child, Command, Stdio},
    sync::{
        Arc,
        Mutex,
        PoisonError,
        atomic::{AtomicUsize, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

use cap_std::{ambient_authority, fs::Dir};
use tempfile::TempDir;

use super::{super::trace::Clock, REAP_GRACE, ReapHooks, RetainWait};

/// Children handed to the test retention seam, keyed by process id so tests
/// running in parallel in one test process stay isolated.
pub(super) static RETAINED: Mutex<Vec<(u32, Child)>> = Mutex::new(Vec::new());

/// Retention wait policies recorded by the test retention seam.
pub(super) static RETAINED_WAITS: Mutex<Vec<(u32, RetainWait)>> = Mutex::new(Vec::new());

/// Bounded wait grants made by the refused-spawn seam, keyed by process id.
pub(super) static FALLBACK_GRANTS: Mutex<Vec<(u32, Duration)>> = Mutex::new(Vec::new());

/// Worker-start attempts made through the refused-retry seam.
pub(super) static RETRY_START_ATTEMPTS: AtomicUsize = AtomicUsize::new(0);

/// Worker-start attempts made through the flaky-retry seam.
pub(super) static FLAKY_RETRY_ATTEMPTS: AtomicUsize = AtomicUsize::new(0);

/// Reports whether `/proc/<pid>` exists, so a zombie differs from a reaped
/// child.
pub(super) fn proc_entry_exists(pid: u32) -> bool {
    Dir::open_ambient_dir(format!("/proc/{pid}"), ambient_authority()).is_ok()
}

/// Retains a spawned child in a slot until the scenario takes it, so an
/// assertion failure still has the teardown failure or slot to clean up.
#[expect(
    clippy::zombie_processes,
    reason = "the child is handed to terminate and then the deferred reaper; the slot is only a \
              fallback for a panicking assertion"
)]
fn spawn_after_publish(root: &TempDir, after_publish: &str) -> (Arc<Mutex<Option<Child>>>, u32) {
    let pid_file = root.path().join("child.pid");
    let script = format!(
        "printf '%s' \"$$\" > '{}'; {after_publish}",
        pid_file.to_string_lossy().replace('\'', "'\\''")
    );
    let child = Command::new("/bin/sh")
        .args(["-c", &script])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .expect("the child should start");
    let deadline = Instant::now() + Duration::from_secs(5);
    let directory = Dir::open_ambient_dir(root.path(), ambient_authority())
        .expect("the scratch root should open");
    loop {
        let published = directory
            .read_to_string("child.pid")
            .ok()
            .and_then(|text| text.trim().parse::<u32>().ok());
        if let Some(pid) = published {
            return (Arc::new(Mutex::new(Some(child))), pid);
        }
        assert!(
            Instant::now() < deadline,
            "the child never published its pid at {}",
            pid_file.display()
        );
        thread::sleep(Duration::from_millis(20));
    }
}

/// Spawns a child that sleeps for thirty seconds, for teardown scenarios.
pub(super) fn sleeping_child(root: &TempDir) -> (Arc<Mutex<Option<Child>>>, u32) {
    spawn_after_publish(root, "exec sleep 30")
}

/// Spawns a child that exits after half a second, for retention retry tests.
pub(super) fn exiting_child(root: &TempDir) -> (Arc<Mutex<Option<Child>>>, u32) {
    spawn_after_publish(root, "exec sleep 0.5")
}

/// Spawns a child that waits for the named file in `root` before exiting, so a
/// regression can hold the child alive until its retention attempt is running.
///
/// The wait is bounded so a panicking assertion cannot strand the child for the
/// lifetime of the test process.
pub(super) fn gated_child(root: &TempDir) -> (Arc<Mutex<Option<Child>>>, u32) {
    let gate_path = root.path().join("gate");
    let gate = gate_path.to_string_lossy().replace('\'', "'\\''");
    spawn_after_publish(
        root,
        &format!(
            "ticks=0; while [ ! -f '{gate}' ] && [ \"$ticks\" -lt 250 ]; do sleep 0.02; \
             ticks=$((ticks + 1)); done; exec sleep 1"
        ),
    )
}

/// Opens the gate for a child spawned by [`gated_child`] in `root`.
pub(super) fn open_gate(root: &TempDir) {
    Dir::open_ambient_dir(root.path(), ambient_authority())
        .expect("the scratch root should open")
        .write("gate", b"go")
        .expect("the child gate should be created");
}

/// Takes the child out of its guard slot for a teardown call.
pub(super) fn take_child(slot: &Arc<Mutex<Option<Child>>>) -> Child {
    slot.lock()
        .ok()
        .and_then(|mut guard| guard.take())
        .expect("the spawned child should still be retained in the test slot")
}

/// A reap wait that always fails, simulating an unconfirmed reap.
pub(super) fn failing_reap_wait(_child: &mut Child, _grace: Duration) -> Result<bool, String> {
    Err("injected reap wait failure".to_owned())
}

/// A reap wait that reports the grace expired, simulating an unreaped child.
///
/// A non-empty grace is rejected so the stub participates in the fallible
/// signature without suppressing the `unnecessary_wraps` diagnostic.
pub(super) fn expired_reap_wait(_child: &mut Child, grace: Duration) -> Result<bool, String> {
    if grace.is_zero() {
        Err("the reap grace must be non-zero".to_owned())
    } else {
        Ok(std::hint::black_box(false))
    }
}

/// A reaper start that is always refused.
pub(super) fn refused_spawn(_work: Box<dyn FnOnce() + Send + 'static>) -> std::io::Result<()> {
    Err(std::io::Error::other("injected reaper start failure"))
}

/// A retry-worker start that counts attempts and always refuses, so the
/// bounded retry path is observable without starting a worker.
pub(super) fn refused_retry_start(
    _work: Box<dyn FnOnce() + Send + 'static>,
) -> std::io::Result<()> {
    RETRY_START_ATTEMPTS.fetch_add(1, Ordering::SeqCst);
    Err(std::io::Error::other("injected retry start failure"))
}

/// A clock whose offset only advances when its test advances it, so a
/// teardown can observe the deadline pass between two time reads.
pub(super) struct SteppingClock;

impl SteppingClock {
    pub(super) fn reset() {
        let mut guard = stepping_clock()
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        guard.1 = Duration::ZERO;
    }

    pub(super) fn advance(by: Duration) {
        let mut guard = stepping_clock()
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        guard.1 = guard.1.saturating_add(by);
    }
}

impl Clock for SteppingClock {
    fn now(&self) -> Instant {
        let guard = stepping_clock()
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        guard.0.checked_add(guard.1).unwrap_or(guard.0)
    }
}

/// The shared stepping-clock state used by the gated deadline regression.
pub(super) fn stepping_clock() -> &'static Mutex<(Instant, Duration)> {
    static CLOCK: std::sync::OnceLock<Mutex<(Instant, Duration)>> = std::sync::OnceLock::new();
    CLOCK.get_or_init(|| Mutex::new((Instant::now(), Duration::ZERO)))
}

/// Refuses the reaper start after advancing the stepping clock past the
/// deadline, so the fallback must recalculate its remaining wait.
pub(super) fn advancing_refused_spawn(
    _work: Box<dyn FnOnce() + Send + 'static>,
) -> std::io::Result<()> {
    SteppingClock::advance(Duration::from_secs(5));
    Err(std::io::Error::other("injected reaper start failure"))
}

/// Refuses the first retention-worker start and then starts the real worker,
/// so recovery within one retention call is observable.
pub(super) fn flaky_retry_start(work: Box<dyn FnOnce() + Send + 'static>) -> std::io::Result<()> {
    if FLAKY_RETRY_ATTEMPTS.fetch_add(1, Ordering::SeqCst) == 0 {
        Err(std::io::Error::other(
            "injected first retry-worker start failure",
        ))
    } else {
        super::spawn_retry_worker(work)
    }
}

/// A bounded wait for the refused-spawn path that records each grace per
/// process id and reports the grace expired, as an unkillable child would.
pub(super) fn recording_expired_reap_wait(
    child: &mut Child,
    grace: Duration,
) -> Result<bool, String> {
    if grace > REAP_GRACE {
        Err("the reap grace must not exceed one reap grace".to_owned())
    } else {
        FALLBACK_GRANTS
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push((child.id(), grace));
        Ok(std::hint::black_box(false))
    }
}

/// Takes the bounded wait grants recorded for one process id.
pub(super) fn take_fallback_grants(pid: u32) -> Vec<Duration> {
    let mut grants = FALLBACK_GRANTS
        .lock()
        .unwrap_or_else(PoisonError::into_inner);
    let selected = grants
        .iter()
        .filter(|(entry, _)| *entry == pid)
        .map(|(_, grace)| *grace)
        .collect();
    grants.retain(|(entry, _)| *entry != pid);
    selected
}

/// A deferred wait that always fails.
pub(super) fn failing_deferred_wait(_child: &mut Child) -> Result<(), String> {
    Err("injected deferred wait failure".to_owned())
}

/// Records a retained handle so the test can assert and clean it up.
pub(super) fn recording_retain(child: Child, wait: RetainWait) {
    let pid = child.id();
    RETAINED_WAITS
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .push((pid, wait));
    RETAINED
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .push((pid, child));
}

/// Takes the retention wait policy recorded for one process id, if any.
pub(super) fn take_retained_wait(pid: u32) -> Option<RetainWait> {
    let mut waits = RETAINED_WAITS
        .lock()
        .unwrap_or_else(PoisonError::into_inner);
    let index = waits.iter().position(|(entry, _)| *entry == pid)?;
    Some(waits.remove(index).1)
}

/// Takes the retained handle for one process id, if the seam received it.
pub(super) fn take_retained(pid: u32) -> Option<Child> {
    let mut retained = RETAINED.lock().unwrap_or_else(PoisonError::into_inner);
    let index = retained.iter().position(|(entry, _)| *entry == pid)?;
    Some(retained.remove(index).1)
}

/// Asserts the retention seam received the direct child with the expected wait,
/// then waits on the retained handle so the test leaves no zombie behind.
pub(super) fn assert_retained_and_reap(pid: u32, expected_wait: RetainWait) {
    let deadline = Instant::now() + Duration::from_secs(3);
    let mut retained = loop {
        if let Some(child) = take_retained(pid) {
            break child;
        }
        assert!(
            Instant::now() < deadline,
            "the retention seam must receive the direct child: pid {pid}"
        );
        thread::sleep(Duration::from_millis(20));
    };
    assert_eq!(
        take_retained_wait(pid),
        Some(expected_wait),
        "the retention seam must receive the expected poll wait: pid {pid}"
    );
    drop(retained.kill());
    drop(retained.wait());
    assert!(
        !proc_entry_exists(pid),
        "the test must reap its retained child: pid {pid}"
    );
}

/// Production hooks with the injected overrides applied.
pub(super) fn hooks_with(
    wait: super::ReapWait,
    spawn: super::ReapSpawn,
    deferred: super::DeferredWait,
    retain: super::RetainChild,
) -> ReapHooks {
    ReapHooks {
        wait,
        spawn,
        deferred,
        kill: super::kill_child,
        retain,
    }
}

/// Waits for the child to disappear from `/proc`, meaning it was reaped.
pub(super) fn wait_until_reaped(pid: u32) -> bool {
    let deadline = Instant::now() + Duration::from_secs(3);
    while Instant::now() < deadline {
        if !proc_entry_exists(pid) {
            return true;
        }
        thread::sleep(Duration::from_millis(20));
    }
    false
}

/// Reports whether `/proc/<pid>` shows a zombie, so the child has exited but
/// its handle has not yet been waited on.
pub(super) fn proc_is_zombie(pid: u32) -> bool {
    let Ok(proc_dir) = Dir::open_ambient_dir("/proc", ambient_authority()) else {
        return false;
    };
    let Ok(stat) = proc_dir.read_to_string(format!("{pid}/stat")) else {
        return false;
    };
    stat.rsplit_once(')')
        .is_some_and(|(_, rest)| rest.trim_start().starts_with('Z'))
}

/// Waits for the child to become a zombie without waiting on its handle.
pub(super) fn wait_until_zombie(pid: u32) -> bool {
    let deadline = Instant::now() + Duration::from_secs(3);
    while Instant::now() < deadline {
        if proc_is_zombie(pid) {
            return true;
        }
        thread::sleep(Duration::from_millis(20));
    }
    false
}

/// Serializes tests sharing the process-wide retention registry so one test
/// cannot observe or satisfy another's retention state.
pub(super) fn retention_guard() -> std::sync::MutexGuard<'static, ()> {
    static LOCK: Mutex<()> = Mutex::new(());
    LOCK.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Waits until the process-wide retention registry is empty and no retry
/// worker is running, so a scenario starts from a clean registry.
pub(super) fn wait_for_retention_idle() {
    let deadline = Instant::now() + Duration::from_secs(3);
    loop {
        let retained = super::UNREAPED
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if retained.children.is_empty() && !retained.is_retrying {
            return;
        }
        drop(retained);
        assert!(
            Instant::now() < deadline,
            "the retention registry must become idle before the scenario starts"
        );
        thread::sleep(Duration::from_millis(20));
    }
}
