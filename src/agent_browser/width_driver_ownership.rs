//! Live `/proc` ownership tests against real child processes.
//!
//! These exercise the production `SystemProcessTable` rather than a fake, so
//! they prove the environment-based ownership rule end to end: an owned child
//! is found and terminated, a labelled stranger is reported but never signalled,
//! and a lookalike command line is not matched.

use std::{
    process::{Command, Stdio},
    thread,
    time::{Duration, Instant},
};

use wait_timeout::ChildExt;

use super::super::ownership::{CaseOwnership, OwnershipScan, ProcessTable, SystemProcessTable};
#[cfg(target_os = "linux")]
use super::super::termination;

/// Kills a process when the test ends, whether it passed or panicked.
///
/// The children below ignore TERM and run an infinite loop, so an assertion
/// failure before the explicit cleanup would otherwise leak them.
#[cfg(target_os = "linux")]
struct KillGuard(u32);

#[cfg(target_os = "linux")]
impl Drop for KillGuard {
    fn drop(&mut self) { termination::signal("-KILL", self.0); }
}

/// Polls the scan until `predicate` holds, so a freshly spawned child that has
/// not yet appeared in `/proc` does not make the test racy under load.
fn scan_until(
    table: &SystemProcessTable,
    ownership: &CaseOwnership,
    predicate: impl Fn(&OwnershipScan) -> bool,
) -> OwnershipScan {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        let scan = table
            .scan(ownership)
            .expect("the process scan should succeed");
        if predicate(&scan) {
            return scan;
        }
        assert!(
            Instant::now() < deadline,
            "the expected ownership state did not appear within the deadline: {scan:?}"
        );
        thread::sleep(Duration::from_millis(50));
    }
}

#[cfg(target_os = "linux")]
#[test]
fn a_known_owned_process_is_found_and_terminated() {
    let namespace = format!("gallus-survivor-{}-{}", std::process::id(), line!());
    // The daemon writes this variable into every workload process, so a test
    // child that inherits it stands in for an owned process without relying on
    // its command line.
    let mut child = Command::new("/bin/sh")
        .args(["-c", "trap '' TERM; while :; do sleep 1; done"])
        .env("AGENT_BROWSER_SESSION", &namespace)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .expect("the survivor process should start");
    let _guard = KillGuard(child.id());
    let ownership = CaseOwnership::new(&namespace, &namespace, Vec::new());
    let table = SystemProcessTable;
    let scan = scan_until(&table, &ownership, |current| {
        current.owned.contains(&child.id())
    });
    table.terminate(&scan.owned, Duration::from_millis(200));
    let status = child
        .wait_timeout(Duration::from_secs(5))
        .expect("the terminated survivor should be reapable");
    assert!(status.is_some(), "the owned process must be terminated");
    let after = scan_until(&table, &ownership, |current| current.owned.is_empty());
    assert!(
        after.owned.is_empty(),
        "no owned process may survive termination"
    );
}

/// A labelled process the case does not own must be reported but never
/// signalled, and the call must still return on time.
#[cfg(target_os = "linux")]
#[test]
fn a_label_only_process_is_unverified_not_killed() {
    let namespace = format!("gallus-label-{}-{}", std::process::id(), line!());
    // The command line names the namespace exactly, but the environment does
    // not carry any lease-scoped value, exactly as an unrelated process that
    // happens to mention the session would look.
    let mut child = Command::new("/bin/sh")
        .args([
            "-c",
            "trap '' TERM; while :; do sleep 1; done",
            namespace.as_str(),
        ])
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .expect("the labelled process should start");
    let _guard = KillGuard(child.id());
    let ownership = CaseOwnership::new(&namespace, &namespace, Vec::new());
    let table = SystemProcessTable;
    let scan = scan_until(&table, &ownership, |current| {
        current.unverified.contains(&child.id())
    });
    assert!(
        !scan.owned.contains(&child.id()),
        "a label in an argument is not proof of ownership: {scan:?}"
    );
    // Termination addresses only verified-owned processes.
    table.terminate(&scan.owned, Duration::from_millis(50));
    assert!(
        child
            .try_wait()
            .expect("the labelled process is inspectable")
            .is_none(),
        "an unverified process must not be signalled"
    );
    drop(child.kill());
    drop(child.wait());
}

#[cfg(target_os = "linux")]
#[test]
fn ownership_requires_a_whole_argument() {
    let namespace = format!("gallus-own-{}-{}", std::process::id(), line!());
    let lookalike = format!("http://example.test/{namespace}.html");
    // A loop keeps `sh` alive as the process whose argv is inspected: a single
    // `sleep 30` body would be exec-optimised into `sleep`, dropping the
    // lookalike argument and no longer testing argument matching at all.
    let mut decoy = Command::new("/bin/sh")
        .args([
            "-c",
            "trap '' TERM; while :; do sleep 1; done",
            lookalike.as_str(),
        ])
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .expect("the decoy process should start");
    let _guard = KillGuard(decoy.id());
    let ownership = CaseOwnership::new(&namespace, &namespace, Vec::new());
    let table = SystemProcessTable;
    // A negative assertion must first establish the decoy is visible in /proc,
    // otherwise the scan could pass merely because the child had not started.
    wait_until_visible(decoy.id());
    let scan = table
        .scan(&ownership)
        .expect("the process scan should succeed");
    assert!(
        !scan.owned.contains(&decoy.id()) && !scan.unverified.contains(&decoy.id()),
        "a command line that merely contains the namespace is not matched: {scan:?}"
    );
    drop(decoy.kill());
    drop(decoy.wait());
}

/// Waits until a freshly spawned process has an entry under `/proc`.
#[cfg(target_os = "linux")]
fn wait_until_visible(pid: u32) {
    use cap_std::{ambient_authority, fs::Dir};

    let name = pid.to_string();
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        let visible = Dir::open_ambient_dir("/proc", ambient_authority())
            .ok()
            .and_then(|proc_dir| proc_dir.open_dir(&name).ok())
            .is_some();
        if visible {
            return;
        }
        assert!(
            Instant::now() < deadline,
            "the child {pid} never appeared under /proc"
        );
        thread::sleep(Duration::from_millis(50));
    }
}
