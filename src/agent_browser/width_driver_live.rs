//! Adapter-level live lanes for ownership and the whole-case deadline.
//!
//! The runner and the process table have their own tests, but the promise is
//! made by the adapter: a case must return on time even when a descendant holds
//! the batch pipe open, an unrelated process that merely names the session must
//! be left alone, and the slot may be reused only when cleanup was verified.
//! These lanes drive the production [`super::super::process::SystemRunner`] and
//! [`super::super::ownership::SystemProcessTable`] through the adapter against a
//! stand-in CLI, so they need Linux and are ignored by default. Run them with
//! `make width-adapter`.

use std::{
    path::Path,
    time::{Duration, Instant},
};

use cap_std::{ambient_authority, fs::Dir};
use tempfile::TempDir;

use super::{
    super::{
        AgentBrowserAdapter,
        AgentBrowserConfig,
        Support,
        admission::OpenAdmission,
        fs::SystemDirectoryOps,
        ownership::SystemProcessTable,
        process::SystemRunner,
        termination,
        trace::SystemClock,
    },
    fake::measure,
    live_cli::{Behaviour, write_cli},
};
use crate::case::CaseStatus;

/// Builds an adapter around the stand-in, letting `configure` adjust budgets.
pub(super) fn adapter_with(
    root: &TempDir,
    behaviour: Behaviour,
    configure: impl FnOnce(&mut AgentBrowserConfig),
) -> Result<AgentBrowserAdapter, String> {
    let executable = write_cli(root.path(), behaviour)?;
    // The lease creates its own runtime entry beneath the configured root, so
    // the root itself must already exist.
    let runtime_root = root.path().join("runtime");
    Dir::create_ambient_dir_all(&runtime_root, ambient_authority())
        .map_err(|error| format!("cannot create the runtime root: {error}"))?;
    let mut config = AgentBrowserConfig::new(executable, root.path().to_path_buf());
    config.runtime_root = runtime_root;
    config.browser_root = root.path().join("browsers");
    configure(&mut config);
    Ok(AgentBrowserAdapter::with_support(
        config,
        Support {
            runner: std::sync::Arc::new(SystemRunner::default()),
            processes: std::sync::Arc::new(SystemProcessTable),
            directories: std::sync::Arc::new(SystemDirectoryOps),
            clock: std::sync::Arc::new(SystemClock),
            admission: std::sync::Arc::new(OpenAdmission),
        },
    ))
}

/// A short-budget adapter, so the lanes finish quickly.
fn adapter(root: &TempDir, behaviour: Behaviour) -> Result<AgentBrowserAdapter, String> {
    adapter_with(root, behaviour, |config| {
        config.case_budget = Duration::from_secs(5);
        config.cleanup_budget = Duration::from_secs(2);
        config.survivor_grace = Duration::from_millis(200);
        config.readiness_budget = Duration::from_secs(1);
    })
}

pub(super) fn scratch_root() -> Result<TempDir, String> {
    TempDir::new().map_err(|error| format!("cannot create the scratch root: {error}"))
}

/// Kills a process when the test ends, whether it passed or panicked.
pub(super) struct KillGuard(pub(super) u32);

impl Drop for KillGuard {
    fn drop(&mut self) { drop(termination::signal("-KILL", self.0)); }
}

pub(super) fn is_alive(pid: u32) -> Result<bool, String> {
    let proc_dir = Dir::open_ambient_dir("/proc", ambient_authority())
        .map_err(|error| format!("cannot open /proc: {error}"))?;
    let directory = match proc_dir.open_dir(pid.to_string()) {
        Ok(directory) => directory,
        Err(error) if termination::is_gone(&error) => return Ok(false),
        Err(error) => return Err(format!("cannot inspect process {pid}: {error}")),
    };
    let stat = match directory.read("stat") {
        Ok(stat) => stat,
        Err(error) if termination::is_gone(&error) => return Ok(false),
        Err(error) => return Err(format!("cannot read process {pid} stat: {error}")),
    };
    let text = String::from_utf8(stat)
        .map_err(|error| format!("process {pid} stat is not UTF-8: {error}"))?;
    // `/proc/<pid>/stat` puts the state after the parenthesised command name,
    // which may itself contain spaces or parentheses. A zombie or dead entry
    // remains visible in `/proc` until reaped but no longer runs code, so tests
    // waiting for termination must treat it as dead. Malformed stat content is
    // kept conservative as alive rather than mistaken for termination.
    let Some(tail) = text
        .rfind(')')
        .and_then(|end| text.get(end.saturating_add(1)..))
    else {
        return Ok(true);
    };
    let state = tail.split_whitespace().next();
    Ok(!matches!(state, Some("Z" | "X" | "x")))
}

/// Polls a fallible `predicate` for up to `limit`, so a signal's effect is not
/// raced and an inspection error is propagated instead of read as termination.
pub(super) fn settles_within(
    limit: Duration,
    mut predicate: impl FnMut() -> Result<bool, String>,
) -> Result<bool, String> {
    let deadline = Instant::now() + limit;
    loop {
        if predicate()? {
            return Ok(true);
        }
        if Instant::now() >= deadline {
            return Ok(false);
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

pub(super) fn recorded(root: &Path, name: &str) -> Result<u32, String> {
    let directory = Dir::open_ambient_dir(root.join("handoff"), ambient_authority())
        .map_err(|error| format!("cannot open the handoff directory: {error}"))?;
    let bytes = directory
        .read(name)
        .map_err(|error| format!("cannot read {name}: {error}"))?;
    String::from_utf8(bytes)
        .map_err(|error| format!("{name} is not UTF-8: {error}"))?
        .trim()
        .parse()
        .map_err(|error| format!("{name} is not a number: {error}"))
}

#[cfg(target_os = "linux")]
#[test]
#[ignore = "drives real processes; run the host lane with `make width-adapter`"]
fn the_control_stand_in_passes_and_leaves_no_survivor() {
    let root = scratch_root().expect("the scratch root should exist");
    let adapter = adapter(&root, Behaviour::Control).expect("the control adapter should build");
    let first = measure(&adapter);
    assert_eq!(
        first.status(),
        CaseStatus::Passed,
        "the control stand-in must measure a passing case: {first:?}"
    );
    let second = measure(&adapter);
    assert_eq!(
        second.status(),
        CaseStatus::Passed,
        "a clean case must leave the slot reusable: {second:?}"
    );
}

#[cfg(target_os = "linux")]
#[test]
#[ignore = "drives real processes; run the host lane with `make width-adapter`"]
fn a_pipe_holder_is_terminated_and_the_slot_is_then_reused() {
    // The CLI exits, but a detached descendant keeps the batch pipe open. The
    // case must give up at its bound, find and terminate the owned descendant
    // during cleanup, and only then reuse the slot for a case that passes.
    let root = scratch_root().expect("the scratch root should exist");
    let adapter =
        adapter(&root, Behaviour::PipeHolder).expect("the pipe-holder adapter should build");
    let started = Instant::now();
    let first = measure(&adapter);
    let elapsed = started.elapsed();
    assert_eq!(
        first.status(),
        CaseStatus::Error,
        "a pipe-holding descendant must fail the case: {first:?}"
    );
    assert!(
        elapsed < Duration::from_secs(9),
        "the whole case must stay near its 5 s budget, not the pipe holder's lifetime: took \
         {elapsed:?}"
    );
    let second = measure(&adapter);
    assert_eq!(
        second.status(),
        CaseStatus::Passed,
        "the slot may be reused once the owned pipe holder was terminated: {second:?}"
    );
}

#[cfg(target_os = "linux")]
#[test]
#[ignore = "drives real processes; run the host lane with `make width-adapter`"]
fn a_namespaced_stranger_is_left_alive_and_quarantines_the_slot() {
    // The stranger names the session but inherits no lease value, so it is not
    // ours to kill. It must survive, and the unverified survivor must keep the
    // slot from being reused.
    let root = scratch_root().expect("the scratch root should exist");
    let adapter = adapter(&root, Behaviour::Stranger).expect("the stranger adapter should build");
    let first = measure(&adapter);
    let pid = recorded(root.path(), "stranger.pid").expect("the stranger pid should be recorded");
    let _guard = KillGuard(pid);
    assert_eq!(
        first.reason().name(),
        "cleanup",
        "an unverified survivor must be reported as a cleanup failure: {first:?}"
    );
    let second = measure(&adapter);
    assert_eq!(
        second.reason().name(),
        "quarantined",
        "the unverified survivor must quarantine the slot: {second:?}"
    );
    assert!(
        is_alive(pid).expect("the unrelated process liveness must be inspectable"),
        "the unrelated process must never be signalled (pid {pid})"
    );
}

#[cfg(target_os = "linux")]
#[test]
#[ignore = "drives real processes; run the host lane with `make width-adapter`"]
fn a_pipe_holder_and_a_namespaced_stranger_are_told_apart() {
    // The owner's regression: the CLI exits while a browser-like descendant
    // still holds the pipe, and an unrelated process names the same session in
    // its arguments. The owned holder must be terminated, the stranger left
    // alone, the case must return on time, and the slot must not be reused
    // until cleanup is verified.
    let root = scratch_root().expect("the scratch root should exist");
    let adapter = adapter(&root, Behaviour::Mixed).expect("the mixed adapter should build");
    let started = Instant::now();
    let first = measure(&adapter);
    let elapsed = started.elapsed();
    let holder = recorded(root.path(), "holder.pid").expect("the holder pid should be recorded");
    let stranger =
        recorded(root.path(), "stranger.pid").expect("the stranger pid should be recorded");
    let _guard = KillGuard(stranger);
    // The pipe holder breaks the batch itself, so the transport failure is
    // primary; the stranger is recorded as the subordinate cleanup reason.
    assert_eq!(
        first.reason().name(),
        "transport",
        "the pipe holder must be the primary failure: {first:?}"
    );
    assert!(
        first
            .subordinate()
            .iter()
            .any(|reason| reason.name() == "cleanup"),
        "the unverified stranger must be retained as a cleanup reason: {first:?}"
    );
    assert!(
        elapsed < Duration::from_secs(9),
        "the mixed case must return near its budget: took {elapsed:?}"
    );
    assert!(
        settles_within(Duration::from_secs(5), || {
            is_alive(holder).map(|alive| !alive)
        })
        .expect("the owned pipe holder liveness must be inspectable"),
        "the owned pipe holder must be terminated (pid {holder})"
    );
    assert!(
        is_alive(stranger).expect("the namespaced stranger liveness must be inspectable"),
        "the namespaced stranger must be left alone (pid {stranger})"
    );
    let second = measure(&adapter);
    assert_eq!(
        second.reason().name(),
        "quarantined",
        "the unverified stranger must block reuse: {second:?}"
    );
}

#[cfg(target_os = "linux")]
#[test]
#[ignore = "drives real processes; run the host lane with `make width-adapter`"]
fn a_timed_out_close_with_an_owned_survivor_stays_in_budget() {
    // The close and the survivor-termination path can both run in one case. The
    // survivor ignores TERM, so terminate sleeps its whole grace before KILL;
    // that grace must be the configured survivor grace capped by the remaining
    // budget, never the whole remainder, or the case would exceed 30 seconds.
    let root = scratch_root().expect("the scratch root should exist");
    let adapter = adapter_with(&root, Behaviour::SlowCloseSurvivor, |_config| {})
        .expect("the slow-close-survivor adapter should build");
    let started = Instant::now();
    let first = measure(&adapter);
    let elapsed = started.elapsed();
    let survivor = recorded(root.path(), "survivor.pid").expect("the survivor pid is recorded");
    // The survivor ignores TERM, so a failed assertion below must not leak it.
    let _guard = KillGuard(survivor);
    assert_eq!(
        first.reason().name(),
        "cleanup",
        "a timed-out close with a survivor is a cleanup failure: {first:?}"
    );
    assert!(
        elapsed < Duration::from_secs(30),
        "the case, including the timed-out close and survivor termination, must stay within 30 s: \
         took {elapsed:?}"
    );
    assert!(
        settles_within(Duration::from_secs(5), || {
            is_alive(survivor).map(|alive| !alive)
        })
        .expect("the owned survivor liveness must be inspectable"),
        "the owned TERM-ignoring survivor must be killed within the case (pid {survivor})"
    );
    let second = measure(&adapter);
    assert_eq!(
        second.reason().name(),
        "quarantined",
        "the timed-out close must still quarantine the slot: {second:?}"
    );
}

#[cfg(target_os = "linux")]
#[test]
#[ignore = "drives real processes; run the host lane with `make width-adapter`"]
fn the_default_case_budget_bounds_a_timed_out_close() {
    // With the production defaults (a 30 s whole-case budget), a close that
    // blocks for 40 s must be cut short inside that budget and followed by
    // cleanup. The floor proves the close was given the whole-case budget and
    // not the short cleanup reserve; the ceiling proves the entire case,
    // including the runner's reap and drain graces, stays within 30 s.
    let root = scratch_root().expect("the scratch root should exist");
    let adapter = adapter_with(&root, Behaviour::SlowClose, |_config| {})
        .expect("the slow-close adapter should build");
    let started = Instant::now();
    let first = measure(&adapter);
    let elapsed = started.elapsed();
    assert_eq!(
        first.reason().name(),
        "cleanup",
        "a timed-out close must be a cleanup failure: {first:?}"
    );
    assert!(
        elapsed >= Duration::from_secs(25),
        "the close must be given the remaining case budget, not the short reserve: took \
         {elapsed:?}"
    );
    assert!(
        elapsed < Duration::from_secs(30),
        "the whole case, including the timed-out close and cleanup, must stay within the 30 s \
         budget: took {elapsed:?}"
    );
    let second = measure(&adapter);
    assert_eq!(
        second.reason().name(),
        "quarantined",
        "a timed-out close must quarantine the slot: {second:?}"
    );
}
