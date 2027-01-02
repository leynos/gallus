//! Live cancellation lanes for the adapter's readiness wait.
//!
//! These lanes drive the production runner, process table and clock against
//! the stand-in CLI, which positively records the readiness process and an
//! owned TERM-ignoring survivor before blocking. They need Linux and are
//! ignored by default; run them with `make width-adapter`.

use std::time::{Duration, Instant};

use tempfile::TempDir;

use super::{
    super::CaseRun,
    fake::{contract, scenario, viewport},
    live::{KillGuard, adapter_with, is_alive, recorded, scratch_root, settles_within},
    live_cli::Behaviour,
};
use crate::case::{BatchOutcome, CancellationToken, CaseStatus, OwnedCaseRequest};

/// Builds an owned request from the shared test fixture values.
fn owned_request() -> OwnedCaseRequest { OwnedCaseRequest::new(contract(), scenario(), viewport()) }

/// Waits for a handoff file to record a pid, bounded so a stuck stand-in fails.
fn wait_for_record(root: &TempDir, name: &str) -> u32 {
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        if let Ok(pid) = recorded(root.path(), name) {
            return pid;
        }
        assert!(
            Instant::now() < deadline,
            "the stand-in CLI never recorded {name}"
        );
        std::thread::sleep(Duration::from_millis(25));
    }
}

#[cfg(target_os = "linux")]
#[test]
#[ignore = "drives real processes; run the host lane with `make width-adapter`"]
fn cancelling_a_blocked_readiness_wait_returns_promptly_and_cleans_up() {
    let root = scratch_root().expect("the scratch root should exist");
    let adapter = adapter_with(&root, Behaviour::BlockReadiness, |config| {
        config.case_budget = Duration::from_secs(10);
        config.cleanup_budget = Duration::from_secs(2);
        config.survivor_grace = Duration::from_millis(200);
        config.readiness_budget = Duration::from_secs(5);
    })
    .expect("the blocked-readiness adapter should build");
    let token = CancellationToken::new();
    let run = CaseRun::start(adapter.clone(), owned_request(), token.clone());
    let readiness_pid = wait_for_record(&root, "readiness.pid");
    let survivor_pid = wait_for_record(&root, "survivor.pid");
    let _guard = KillGuard(survivor_pid);
    let cancelled_at = Instant::now();
    token.cancel();
    let partial = run.wait_until_result(Duration::from_secs(2));
    let elapsed = cancelled_at.elapsed();
    assert!(
        elapsed < Duration::from_secs(2),
        "cancellation must return promptly, took {elapsed:?}"
    );
    assert_eq!(
        partial.reason().name(),
        "cancelled",
        "the partial report must carry the cancellation reason: {partial:?}"
    );
    let evidence = partial
        .evidence()
        .expect("a partial report after the lease must carry session evidence");
    assert!(
        evidence.session.starts_with("gallus-"),
        "the partial report must carry the real session: {evidence:?}"
    );
    assert!(
        settles_within(Duration::from_secs(5), || {
            is_alive(readiness_pid).map(|alive| !alive)
        })
        .expect("the readiness process liveness must be inspectable"),
        "the cancelled readiness process must be terminated (pid {readiness_pid})"
    );
    let finished = run.wait_completed_result();
    assert_eq!(
        finished.reason().name(),
        "cancelled",
        "verified cleanup must keep the cancellation reason: {finished:?}"
    );
    assert!(
        settles_within(Duration::from_secs(5), || {
            is_alive(survivor_pid).map(|alive| !alive)
        })
        .expect("the owned survivor liveness must be inspectable"),
        "the owned survivor must be terminated during cleanup (pid {survivor_pid})"
    );
    let clean = CaseRun::start(adapter, owned_request(), CancellationToken::new());
    let next = clean.wait_until_result(Duration::from_secs(10));
    assert_eq!(
        next.status(),
        CaseStatus::Passed,
        "the slot must be reusable after verified cleanup: {next:?}"
    );
    assert_eq!(
        next.evidence().map(|next_evidence| next_evidence.batch),
        Some(BatchOutcome::Completed),
        "the follow-up case must complete normally"
    );
}
