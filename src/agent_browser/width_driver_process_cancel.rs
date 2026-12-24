//! Wait-deadline and cancellation tests for the process runner.

use std::{
    ffi::OsString,
    path::{Path, PathBuf},
    sync::{
        Arc,
        Mutex,
        atomic::{AtomicBool, AtomicU64, Ordering},
        mpsc,
    },
    thread,
    time::{Duration, Instant},
};

use super::live::{is_alive, recorded, settles_within};
use crate::{
    agent_browser::{
        process::{Deadline, ProcessRunner, ProcessSpec, SystemRunner},
        termination,
        trace::Clock,
    },
    case::{CancellationToken, MeasurementFailure},
};

/// Creates the handoff directory used by commands under test to publish pids.
fn handoff_root() -> (tempfile::TempDir, PathBuf) {
    let root = tempfile::TempDir::new().expect("the scratch root should exist");
    let handoff = root.path().join("handoff");
    cap_std::fs::Dir::create_ambient_dir_all(&handoff, cap_std::ambient_authority())
        .expect("the handoff directory should be creatable");
    (root, handoff)
}

/// Escapes a path for interpolation into a `/bin/sh` script.
fn shell_path(path: &Path) -> String { path.to_string_lossy().replace('\'', "'\\''") }

/// Polls for a pid that a command publishes, bounded so a stuck command fails.
fn wait_for_recorded(root: &Path, name: &str) -> u32 {
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        if let Ok(pid) = recorded(root, name) {
            return pid;
        }
        assert!(
            Instant::now() < deadline,
            "the command never published {name} under {}",
            root.display()
        );
        thread::sleep(Duration::from_millis(20));
    }
}

/// Returns the command name of a live process from `/proc/<pid>/comm`.
fn process_name(pid: u32) -> Option<String> {
    let directory =
        cap_std::fs::Dir::open_ambient_dir(format!("/proc/{pid}"), cap_std::ambient_authority())
            .ok()?;
    let bytes = directory.read("comm").ok()?;
    String::from_utf8(bytes)
        .ok()
        .map(|name| name.trim().to_owned())
}

/// Waits until a command has entered its `sleep`, proving cancellation cannot
/// arrive before the wait starts.
fn wait_until_sleeping(pid: u32) {
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        if process_name(pid).as_deref() == Some("sleep") {
            return;
        }
        assert!(
            Instant::now() < deadline,
            "the child process {pid} never entered its sleep wait"
        );
        thread::sleep(Duration::from_millis(20));
    }
}

/// Waits until a command is gone from `/proc`, bounded so a leaked process
/// still fails the teardown assertion.
fn settle_dead(pid: u32, what: &str) {
    let settled = settles_within(Duration::from_secs(3), || is_alive(pid).map(|alive| !alive))
        .expect("the process liveness must be inspectable");
    assert!(
        settled,
        "{what} must be terminated; pid {pid} is still alive"
    );
}

/// Builds a cancellable shell spec with a bounded deadline.
fn cancellable_spec(script: &str, token: CancellationToken) -> ProcessSpec {
    ProcessSpec {
        program: PathBuf::from("/bin/sh"),
        arguments: vec![OsString::from("-c"), OsString::from(script)],
        environment: vec![(OsString::from("PATH"), OsString::from("/usr/bin:/bin"))],
        working_directory: None,
        stdin: Vec::new(),
        deadline: Deadline::after(Duration::from_secs(20)),
        cancellation: Some(token),
        started_event: None,
    }
}

#[cfg(target_os = "linux")]
#[test]
fn a_cancelled_child_is_terminated_promptly() {
    let (root, handoff) = handoff_root();
    let pid_file = handoff.join("child.pid");
    let script = format!(
        "printf '%s' \"$$\" > '{}'; exec sleep 30",
        shell_path(&pid_file)
    );
    // The child records its own pid and replaces itself with `sleep 30`, so
    // the process group identifier is that pid. Cancellation happens only
    // after the child is observably sleeping, and the test then asserts the
    // whole group is gone.
    let token = CancellationToken::new();
    let cancel_token = token.clone();
    let spec = cancellable_spec(&script, token);
    let root_path = root.path().to_path_buf();
    let canceller = thread::spawn(move || {
        let pid = wait_for_recorded(&root_path, "child.pid");
        wait_until_sleeping(pid);
        cancel_token.cancel();
        pid
    });
    let started = Instant::now();
    let outcome = SystemRunner::default().run(&spec);
    let child_pid = canceller
        .join()
        .expect("the canceller thread should finish");
    assert!(
        matches!(outcome, Err(MeasurementFailure::Cancelled { .. })),
        "a cancelled wait must report cancellation, not a timeout: {outcome:?}"
    );
    assert!(
        started.elapsed() < Duration::from_secs(5),
        "cancellation must end a long wait promptly, took {:?}",
        started.elapsed()
    );
    settle_dead(child_pid, "the cancelled child");
    assert!(
        !termination::process_group_exists(child_pid),
        "the cancelled child's process group must have no surviving process (pgid {child_pid})"
    );
}

#[cfg(target_os = "linux")]
#[test]
fn a_cancelled_collection_stops_waiting_for_a_lingering_descendant_promptly() {
    let (root, handoff) = handoff_root();
    let child_file = handoff.join("child.pid");
    let descendant_file = handoff.join("descendant.pid");
    let script = format!(
        "printf '%s' \"$$\" > '{}'; sleep 30 & printf '%s' \"$!\" > '{}'; exit 0",
        shell_path(&child_file),
        shell_path(&descendant_file)
    );
    // The direct child records its pid and exits at once, while a descendant
    // keeps the output pipes open for thirty seconds. Cancellation happens
    // only after the direct child is gone and the descendant is still alive.
    let token = CancellationToken::new();
    let cancel_token = token.clone();
    let spec = cancellable_spec(&script, token);
    let root_path = root.path().to_path_buf();
    let canceller = thread::spawn(move || {
        let direct_pid = wait_for_recorded(&root_path, "child.pid");
        let descendant_pid = wait_for_recorded(&root_path, "descendant.pid");
        settle_dead(direct_pid, "the direct child");
        assert!(
            is_alive(descendant_pid)
                .expect("the lingering descendant liveness must be inspectable"),
            "the lingering descendant must still hold the output pipes before cancellation (pid \
             {descendant_pid})"
        );
        cancel_token.cancel();
        descendant_pid
    });
    let started = Instant::now();
    let outcome = SystemRunner::default().run(&spec);
    let descendant_pid = canceller
        .join()
        .expect("the canceller thread should finish");
    assert!(
        matches!(outcome, Err(MeasurementFailure::Cancelled { .. })),
        "a cancelled drain must report cancellation, not wait out its grace: {outcome:?}"
    );
    assert!(
        started.elapsed() < Duration::from_secs(3),
        "cancellation must stop drain collection promptly, took {:?}",
        started.elapsed()
    );
    settle_dead(
        descendant_pid,
        "the lingering descendant after cancelled collection",
    );
}

/// A clock that gates its second read so a test can expire a deadline after
/// resolution and before the runner's pre-spawn check.
struct PreSpawnGateClock {
    base: Instant,
    offset_nanos: AtomicU64,
    calls: AtomicU64,
    reached: mpsc::Sender<()>,
    release: Mutex<Option<mpsc::Receiver<()>>>,
}

impl PreSpawnGateClock {
    fn advance(&self, duration: Duration) {
        let nanos = u64::try_from(duration.as_nanos()).unwrap_or(u64::MAX);
        self.offset_nanos.fetch_add(nanos, Ordering::SeqCst);
    }
}

impl Clock for PreSpawnGateClock {
    fn now(&self) -> Instant {
        if self.calls.fetch_add(1, Ordering::SeqCst) == 1 {
            let _ = self.reached.send(()).ok();
            if let Some(receiver) = self.release.lock().ok().and_then(|mut slot| slot.take()) {
                receiver
                    .recv_timeout(Duration::from_secs(5))
                    .expect("the pre-spawn gate must be released within the bound");
            }
        }
        self.base
            .checked_add(Duration::from_nanos(
                self.offset_nanos.load(Ordering::SeqCst),
            ))
            .unwrap_or(self.base)
    }
}

/// An expiry observed after deadline resolution and before spawning must
/// reject the launch without starting the executable.
#[test]
fn an_expiry_after_deadline_resolution_starts_no_child() {
    let root = tempfile::TempDir::new().expect("the marker root should exist");
    let marker = root.path().join("spawned");
    let marker_text = shell_path(&marker);
    let base = Instant::now();
    let (reached_tx, reached_rx) = mpsc::channel();
    let (release_tx, release_rx) = mpsc::channel();
    let clock = Arc::new(PreSpawnGateClock {
        base,
        offset_nanos: AtomicU64::new(0),
        calls: AtomicU64::new(0),
        reached: reached_tx,
        release: Mutex::new(Some(release_rx)),
    });
    let gate_clock = Arc::clone(&clock);
    let releaser = thread::spawn(move || {
        reached_rx
            .recv_timeout(Duration::from_secs(5))
            .expect("the runner must resolve the deadline before the pre-spawn check");
        gate_clock.advance(Duration::from_secs(1));
        release_tx
            .send(())
            .expect("the pre-spawn gate must release after the clock advances");
    });
    let spec = ProcessSpec {
        program: PathBuf::from("/bin/sh"),
        arguments: vec![
            OsString::from("-c"),
            OsString::from(format!("printf spawned > '{marker_text}'")),
        ],
        environment: vec![(OsString::from("PATH"), OsString::from("/usr/bin:/bin"))],
        working_directory: None,
        stdin: Vec::new(),
        deadline: Deadline::at(base + Duration::from_millis(500)),
        cancellation: None,
        started_event: None,
    };
    let outcome = SystemRunner::new(clock as Arc<dyn Clock>).run_observed(&spec);
    releaser
        .join()
        .expect("the pre-spawn gate thread should finish");
    let Err(failure) = outcome else {
        panic!("an expiry after resolution must reject the launch: {outcome:?}");
    };
    assert!(
        !marker.exists(),
        "a rejected pre-spawn launch must not start the executable: {}",
        marker.display()
    );
    assert!(
        !failure.is_launched(),
        "an expiry after resolution is a pre-launch rejection: {failure:?}"
    );
    assert!(
        matches!(
            failure.failure(),
            MeasurementFailure::Timeout { phase } if phase == "batch"
        ),
        "the rejected launch must report a batch timeout: {failure:?}"
    );
}

/// A clock that reports a setup delay after its first deadline resolution.
struct DelayedAfterResolutionClock {
    base: Instant,
    delay: Duration,
    resolved: AtomicBool,
}

impl Clock for DelayedAfterResolutionClock {
    fn now(&self) -> Instant {
        if self.resolved.swap(true, Ordering::SeqCst) {
            self.base.checked_add(self.delay).unwrap_or(self.base)
        } else {
            self.base
        }
    }
}

/// A setup delay after the deadline is resolved must not give the child wait
/// a fresh budget from the delayed instant.
#[test]
fn a_setup_delay_does_not_grant_the_child_wait_a_fresh_deadline() {
    let base = Instant::now();
    let clock = Arc::new(DelayedAfterResolutionClock {
        base,
        // The delay crosses the wait allowance (half of the two-second budget)
        // so a fresh wait deadline would grant real time, while leaving half
        // of the absolute budget for prompt teardown.
        delay: Duration::from_millis(1500),
        resolved: AtomicBool::new(false),
    });
    let spec = ProcessSpec {
        program: PathBuf::from("/bin/sh"),
        arguments: vec![OsString::from("-c"), OsString::from("exec sleep 30")],
        environment: vec![(OsString::from("PATH"), OsString::from("/usr/bin:/bin"))],
        working_directory: None,
        stdin: Vec::new(),
        deadline: Deadline::after(Duration::from_secs(2)),
        cancellation: None,
        started_event: None,
    };
    let started = Instant::now();
    let outcome = SystemRunner::new(clock as Arc<dyn Clock>).run(&spec);
    let elapsed = started.elapsed();
    assert!(
        matches!(
            outcome,
            Err(MeasurementFailure::Timeout { ref phase }) if phase == "batch"
        ),
        "the delayed setup must time out the child wait: {outcome:?}"
    );
    assert!(
        elapsed < Duration::from_millis(500),
        "the child wait must use the deadline anchored at launch, not a fresh budget from the \
         delayed clock: took {elapsed:?}"
    );
}
