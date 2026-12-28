//! Live default-budget test for a delayed directory removal.
//!
//! The production 30-second caller budget must still bound `measure` when a
//! synchronous directory removal is gated past it. The supervisor keeps the
//! slot, admission and removal until the gate releases.

use std::{
    path::Path,
    sync::{Arc, Mutex, atomic::AtomicBool, mpsc},
    time::{Duration, Instant},
};

use cap_std::{ambient_authority, fs::Dir};

use super::{
    super::{
        AgentBrowserAdapter,
        AgentBrowserConfig,
        Support,
        admission::OpenAdmission,
        ownership::SystemProcessTable,
        process::SystemRunner,
        trace::SystemClock,
    },
    cancel_support::GatedDirectories,
    fake::measure,
    live::scratch_root,
    live_cli::{Behaviour, write_cli},
};
use crate::case::{BatchOutcome, CaseResult, CaseStatus};

/// Scheduling allowance above the 30-second caller budget.
const CALLER_TOLERANCE: Duration = Duration::from_secs(2);

/// Reports whether the scratch root still holds a case lease directory.
fn has_case_directory(root: &Path) -> std::io::Result<bool> {
    let directory = Dir::open_ambient_dir(root, ambient_authority())?;
    for entry in directory.entries()? {
        if entry?.file_name().to_string_lossy().starts_with("case-") {
            return Ok(true);
        }
    }
    Ok(false)
}

#[test]
fn an_unreadable_scratch_root_is_not_reported_as_empty() {
    let root = tempfile::tempdir().expect("the fixture root must exist");
    let missing = root.path().join("missing");
    assert!(
        has_case_directory(&missing).is_err(),
        "a missing scratch root must produce an inspection error"
    );
}

/// Releases the delayed removal gate when the test unwinds.
struct ReleaseOnDrop(Option<mpsc::Sender<()>>);

impl ReleaseOnDrop {
    fn send(&mut self) {
        if let Some(sender) = self.0.take() {
            let _ = sender.send(()).ok();
        }
    }
}

impl Drop for ReleaseOnDrop {
    fn drop(&mut self) { self.send(); }
}

/// Measures the adapter while removal is gated, returning at the caller budget.
/// A receive failure releases the gate before propagating so the scoped
/// measurement thread can finish and be joined.
fn await_gated_result(
    adapter: &AgentBrowserAdapter,
    reached_rx: &mpsc::Receiver<()>,
    release: &mut ReleaseOnDrop,
) -> CaseResult {
    let (result_tx, result_rx) = mpsc::channel();
    std::thread::scope(|scope| {
        let handle = scope.spawn(|| {
            let result = measure(adapter);
            if result_tx.send(result).is_err() {
                // The test stopped listening; its assertions report the result.
            }
        });
        if let Err(error) = reached_rx.recv_timeout(Duration::from_secs(40)) {
            release.send();
            panic!("the directory removal must enter before the caller deadline: {error}");
        }
        let pending = match result_rx.recv_timeout(Duration::from_secs(40)) {
            Ok(pending) => pending,
            Err(error) => {
                release.send();
                panic!(
                    "measure must return at its 30-second caller budget while removal is gated: \
                     {error}"
                );
            }
        };
        handle.join().expect("the measure thread should finish");
        pending
    })
}

/// Asserts the default-budget result is pending cleanup with its measurement.
fn assert_pending_outcome(pending: &CaseResult, elapsed: Duration, budget: Duration) {
    assert!(
        elapsed >= budget.saturating_sub(CALLER_TOLERANCE),
        "the gated removal must not release the caller before its budget: took {elapsed:?}"
    );
    assert!(
        elapsed < budget + CALLER_TOLERANCE,
        "the caller must return within the 30-second budget plus scheduling tolerance: took \
         {elapsed:?}"
    );
    assert_eq!(
        pending.reason().name(),
        "cleanup",
        "a gated removal must return a pending cleanup result: {pending:?}"
    );
    assert!(
        pending
            .reason()
            .detail()
            .is_some_and(|detail| detail.contains("pending")),
        "the pending deadline detail must be explicit: {pending:?}"
    );
    assert_eq!(
        pending.measured(),
        Some(720),
        "the pending result must retain its validated measurement: {pending:?}"
    );
    assert_eq!(
        pending.evidence().map(|evidence| evidence.batch),
        Some(BatchOutcome::Completed),
        "the pending result must retain completed evidence: {pending:?}"
    );
}

/// Asserts a competing case is rejected while removal holds ownership.
fn assert_busy_before_release(adapter: &AgentBrowserAdapter) {
    let busy = measure(adapter);
    assert_eq!(
        busy.reason().name(),
        "busy",
        "a competing case must be rejected before the removal gate releases: {busy:?}"
    );
}

#[cfg(target_os = "linux")]
#[test]
#[ignore = "drives real processes; run the host lane with `make width-adapter`"]
fn the_default_budget_bounds_a_delayed_removal() {
    let root = scratch_root().expect("the scratch root should exist");
    let executable =
        write_cli(root.path(), Behaviour::Control).expect("the control CLI should be written");
    let runtime_root = root.path().join("runtime");
    Dir::create_ambient_dir_all(&runtime_root, ambient_authority())
        .expect("the runtime root should be creatable");
    let mut config = AgentBrowserConfig::new(executable, root.path().to_path_buf());
    config.runtime_root = runtime_root;
    config.browser_root = root.path().join("browsers");
    let (reached_tx, reached_rx) = mpsc::channel();
    let (release_tx, release_rx) = mpsc::channel();
    let directories = Arc::new(GatedDirectories {
        reached: reached_tx,
        release: Mutex::new(release_rx),
        released: AtomicBool::new(false),
    });
    let adapter = AgentBrowserAdapter::with_support(
        config.clone(),
        Support {
            runner: Arc::new(SystemRunner::default()),
            processes: Arc::new(SystemProcessTable),
            directories,
            clock: Arc::new(SystemClock),
            admission: Arc::new(OpenAdmission),
        },
    );
    let _drain = adapter.drain_guard();
    let mut release = ReleaseOnDrop(Some(release_tx));
    let started = Instant::now();
    let pending = await_gated_result(&adapter, &reached_rx, &mut release);
    assert_pending_outcome(&pending, started.elapsed(), config.case_budget);
    assert!(
        has_case_directory(root.path()).expect("the scratch root must be inspectable"),
        "the case directory must remain while removal is gated"
    );
    assert_busy_before_release(&adapter);
    release.send();
    adapter.drain();
    assert!(
        !has_case_directory(root.path()).expect("the scratch root must be inspectable"),
        "the released removal must remove the case directory"
    );
    let follow_up = measure(&adapter);
    assert_eq!(
        follow_up.status(),
        CaseStatus::Passed,
        "the slot must be reusable after the delayed removal verifies: {follow_up:?}"
    );
}
