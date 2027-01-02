//! Process-launch deadline regressions around the pre-spawn and post-spawn
//! boundaries.
//!
//! One gated clock expires the deadline after the runner resolved it and before
//! its pre-spawn check; another holds the first clock read after the child has
//! started, advancing past the original wait allowance while the child is still
//! alive. Together they prove that a delayed launch or setup cannot start a
//! child after expiry and that a post-spawn delay cannot grant a fresh wait
//! budget or leave the child unreaped.

use std::{
    ffi::OsString,
    path::{Path, PathBuf},
    sync::{
        Arc,
        Mutex,
        atomic::{AtomicU64, Ordering},
        mpsc,
    },
    thread,
    time::{Duration, Instant},
};

use tempfile::TempDir;

use crate::{
    agent_browser::{
        process::{Deadline, ProcessOutput, ProcessRunner, ProcessSpec, SystemRunner},
        trace::Clock,
    },
    case::MeasurementFailure,
};

/// Escapes a path for interpolation into a `/bin/sh` script.
fn shell_path(path: &Path) -> String { path.to_string_lossy().replace('\'', "'\\''") }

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

/// The inputs and outcome of the pre-spawn expiry scenario.
struct PreSpawnOutcome {
    _root: TempDir,
    marker: PathBuf,
    outcome: Result<ProcessOutput, crate::agent_browser::process::ProcessFailure>,
}

/// Runs one runner whose second clock read is gated and expired before spawn.
fn run_pre_spawn_expiry() -> PreSpawnOutcome {
    let root = TempDir::new().expect("the marker root should exist");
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
    PreSpawnOutcome {
        _root: root,
        marker,
        outcome,
    }
}

/// An expiry observed after deadline resolution and before spawning must
/// reject the launch without starting the executable.
#[test]
fn an_expiry_after_deadline_resolution_starts_no_child() {
    let PreSpawnOutcome {
        _root,
        marker,
        outcome,
    } = run_pre_spawn_expiry();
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

#[cfg(target_os = "linux")]
use std::sync::atomic::AtomicBool;

#[cfg(target_os = "linux")]
use cap_std::{ambient_authority, fs::Dir};

#[cfg(target_os = "linux")]
use super::live::{is_alive, recorded, settles_within};
#[cfg(target_os = "linux")]
use crate::agent_browser::termination;

/// Reports whether `/proc/<pid>` exists, so a zombie differs from a reaped
/// child.
#[cfg(target_os = "linux")]
fn proc_entry_exists(pid: u32) -> bool {
    Dir::open_ambient_dir(format!("/proc/{pid}"), ambient_authority()).is_ok()
}

/// A clock that gates its first read after a child has started.
#[cfg(target_os = "linux")]
struct PostSpawnGateClock {
    base: Instant,
    offset_nanos: AtomicU64,
    marker: PathBuf,
    reached: mpsc::Sender<()>,
    release: Mutex<mpsc::Receiver<()>>,
    gated: AtomicBool,
}

#[cfg(target_os = "linux")]
impl PostSpawnGateClock {
    fn advance(&self, duration: Duration) {
        let nanos = u64::try_from(duration.as_nanos()).unwrap_or(u64::MAX);
        self.offset_nanos.fetch_add(nanos, Ordering::SeqCst);
    }
    fn should_gate(&self) -> bool {
        !self.gated.load(Ordering::SeqCst)
            && self.marker.exists()
            && !self.gated.swap(true, Ordering::SeqCst)
    }

    fn wait_for_release(&self) {
        let _ = self.reached.send(()).ok();
        let receiver = self
            .release
            .lock()
            .expect("the post-spawn gate release lock should not be poisoned");
        receiver
            .recv_timeout(Duration::from_secs(5))
            .expect("the post-spawn gate must be released within the bound");
    }
}

#[cfg(target_os = "linux")]
impl Clock for PostSpawnGateClock {
    fn now(&self) -> Instant {
        if self.should_gate() {
            self.wait_for_release();
        }
        self.base
            .checked_add(Duration::from_nanos(
                self.offset_nanos.load(Ordering::SeqCst),
            ))
            .unwrap_or(self.base)
    }
}

/// The shared pieces of the post-spawn delay scenario.
#[cfg(target_os = "linux")]
struct PostSpawnHarness {
    root: TempDir,
    pid_file: PathBuf,
    clock: Arc<PostSpawnGateClock>,
    reached: mpsc::Receiver<()>,
    release: mpsc::Sender<()>,
}

/// Builds a shell command that records its pid and then sleeps.
#[cfg(target_os = "linux")]
fn pid_recording_script(pid_file: &Path) -> String {
    format!(
        "printf '%s' \"$$\" > '{}'; exec sleep 10",
        shell_path(pid_file)
    )
}

/// Creates the post-spawn harness with a gated clock and a sleeping child.
#[cfg(target_os = "linux")]
fn post_spawn_harness() -> PostSpawnHarness {
    let root = TempDir::new().expect("the post-spawn root should exist");
    let handoff = root.path().join("handoff");
    Dir::create_ambient_dir_all(&handoff, ambient_authority())
        .expect("the handoff directory should be creatable");
    let pid_file = handoff.join("child.pid");
    let (reached_tx, reached_rx) = mpsc::channel();
    let (release_tx, release_rx) = mpsc::channel();
    let clock = Arc::new(PostSpawnGateClock {
        base: Instant::now(),
        offset_nanos: AtomicU64::new(0),
        marker: pid_file.clone(),
        reached: reached_tx,
        release: Mutex::new(release_rx),
        gated: AtomicBool::new(false),
    });
    PostSpawnHarness {
        root,
        pid_file,
        clock,
        reached: reached_rx,
        release: release_tx,
    }
}

/// Starts the thread that advances the clock after the child has started and
/// returns the child PID and release time.
#[cfg(target_os = "linux")]
fn spawn_post_spawn_releaser(
    root: PathBuf,
    clock: Arc<PostSpawnGateClock>,
    reached: mpsc::Receiver<()>,
    release: mpsc::Sender<()>,
) -> thread::JoinHandle<(u32, Instant)> {
    thread::spawn(move || {
        reached
            .recv_timeout(Duration::from_secs(5))
            .expect("the runner must read the clock after the child starts");
        let deadline = Instant::now() + Duration::from_secs(5);
        let pid = loop {
            if let Ok(pid) = recorded(&root, "child.pid") {
                break pid;
            }
            assert!(
                Instant::now() < deadline,
                "the child never published child.pid under {}",
                root.display()
            );
            thread::sleep(Duration::from_millis(20));
        };
        assert!(
            is_alive(pid).expect("the child liveness must be inspectable"),
            "the child must be running before the post-spawn delay advances the clock"
        );
        clock.advance(Duration::from_millis(1500));
        release
            .send(())
            .expect("the post-spawn gate must release after the clock advances");
        (pid, Instant::now())
    })
}

/// Asserts the delayed child wait timed out promptly and left no child behind.
#[cfg(target_os = "linux")]
fn assert_delayed_child_timed_out(
    outcome: Result<ProcessOutput, crate::agent_browser::process::ProcessFailure>,
    pid: u32,
    launched_at: Instant,
    released_at: Instant,
) {
    let elapsed = released_at.elapsed();
    let Err(failure) = outcome else {
        panic!("the delayed child wait must time out: {outcome:?}");
    };
    assert!(
        matches!(
            failure.failure(),
            MeasurementFailure::Timeout { phase } if phase == "batch"
        ),
        "the delayed child wait must report a batch timeout: {failure:?}"
    );
    assert!(
        elapsed < Duration::from_millis(800),
        "the wait must use the launch-anchored deadline, not a fresh budget: took {elapsed:?}"
    );
    // The granted budget is two seconds; the extra 500 ms is a scheduling
    // allowance for the test host, so the full launch-to-return duration stays
    // within the original budget rather than a fresh one.
    let total = launched_at.elapsed();
    assert!(
        total < Duration::from_millis(2_500),
        "the whole launch must stay within the granted budget plus allowance: took {total:?}"
    );
    let settled = settles_within(Duration::from_secs(3), || {
        Ok(!termination::process_group_exists(pid) && !proc_entry_exists(pid))
    })
    .expect("the process liveness must be inspectable");
    assert!(
        settled,
        "the child must be terminated and reaped with no process left in its group (pgid {pid})"
    );
    assert!(
        !is_alive(pid).expect("the child liveness must be inspectable"),
        "the delayed child must not remain alive or as a zombie: pid {pid}"
    );
    assert!(
        !proc_entry_exists(pid),
        "the terminated child must be reaped, not left as a zombie: pid {pid}"
    );
}

/// A post-spawn delay must not give the child wait a fresh budget: the runner
/// times out promptly at the original deadline and terminates and reaps the
/// child.
#[cfg(target_os = "linux")]
#[test]
fn a_post_spawn_delay_does_not_grant_the_child_wait_a_fresh_deadline() {
    let harness = post_spawn_harness();
    let releaser = spawn_post_spawn_releaser(
        harness.root.path().to_path_buf(),
        Arc::clone(&harness.clock),
        harness.reached,
        harness.release,
    );
    let spec = ProcessSpec {
        program: PathBuf::from("/bin/sh"),
        arguments: vec![
            OsString::from("-c"),
            OsString::from(pid_recording_script(&harness.pid_file)),
        ],
        environment: vec![(OsString::from("PATH"), OsString::from("/usr/bin:/bin"))],
        working_directory: Some(harness.root.path().join("handoff")),
        // A child that sleeps without reading stdin fills the pipe, so the
        // runner's stdin handoff wait keeps polling the clock and reaches the
        // post-spawn gate before computing its child-wait deadline.
        stdin: vec![b'x'; 128 * 1024],
        deadline: Deadline::after(Duration::from_secs(2)),
        cancellation: None,
        started_event: None,
    };
    let launched_at = Instant::now();
    let outcome =
        SystemRunner::new(Arc::clone(&harness.clock) as Arc<dyn Clock>).run_observed(&spec);
    let (pid, released_at) = releaser
        .join()
        .expect("the post-spawn gate thread should finish");
    assert_delayed_child_timed_out(outcome, pid, launched_at, released_at);
}
