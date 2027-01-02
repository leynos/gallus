//! Coherent partial-snapshot tests for supervised case failures.
//!
//! The sampler polls `CaseRun::cancellation_report` while a readiness failure
//! is published and asserts the first failure-bearing snapshot already carries
//! the aggregate failed batch, rather than observing a stale interim batch.

use std::{
    sync::{Arc, mpsc},
    time::Duration,
};

use tempfile::TempDir;

use super::{
    cancel_support::{Gate, GatedRunner, READINESS, gated_adapter, owned_request, short_config},
    fake::{FakeRunner, Mode},
};
use crate::{
    agent_browser::{CaseRun, admission::OpenAdmission, process::ProcessRunner},
    case::{BatchOutcome, CancellationToken, CaseResult},
};

/// Returns the readiness cancellation report when one is published.
fn readiness_report(run: &CaseRun) -> Option<CaseResult> {
    run.cancellation_report()
        .filter(|report| report.reason().name() == "readiness")
}

/// Waits for the first cancellation report carrying the readiness failure.
fn sampled_readiness_failure(run: &CaseRun) -> Option<CaseResult> {
    loop {
        let report = readiness_report(run);
        if report.is_some() {
            return report;
        }
        if run.is_finished() {
            // Publication precedes completion; re-read after observing
            // completion so a readiness report published in between is seen.
            return readiness_report(run);
        }
    }
}

/// Publishes the first readiness failure snapshot to the waiting test.
fn sample_first_failure(
    run: &CaseRun,
    started_tx: &mpsc::Sender<()>,
    report_tx: &mpsc::Sender<CaseResult>,
) {
    if started_tx.send(()).is_err() {
        return;
    }
    let Some(report) = sampled_readiness_failure(run) else {
        return;
    };
    if report_tx.send(report).is_err() {
        // The test stopped listening after a timeout.
    }
}

#[test]
fn the_first_failure_snapshot_carries_the_failed_batch() {
    let root = TempDir::new().expect("the scratch root should exist");
    for iteration in 0..16 {
        let mut settings = super::well_formed();
        settings.fail_at = Some(3);
        let inner = FakeRunner::new(Mode::WellFormed(settings));
        let (gate, reached, release) = Gate::new(READINESS);
        let runner: Arc<dyn ProcessRunner> = Arc::new(GatedRunner {
            inner: Arc::clone(&inner),
            gate,
        });
        let adapter = gated_adapter(runner, Arc::new(OpenAdmission), short_config(&root));
        let run = CaseRun::start(adapter, owned_request(), CancellationToken::new());
        reached
            .recv_timeout(Duration::from_secs(5))
            .expect("the readiness stage must be reached before the failure snapshot");
        let (started_tx, started_rx) = mpsc::channel();
        let (report_tx, report_rx) = mpsc::channel();
        let sampler_run = run.clone();
        let first = std::thread::scope(|scope| {
            let sampler = scope.spawn(move || {
                sample_first_failure(&sampler_run, &started_tx, &report_tx);
            });
            started_rx
                .recv_timeout(Duration::from_secs(5))
                .expect("the snapshot sampler must start before the failure is released");
            release
                .send(())
                .expect("the readiness gate should release the failure");
            let first = report_rx.recv_timeout(Duration::from_secs(5));
            let finished = run.wait_completed_result();
            sampler.join().expect("the snapshot sampler should finish");
            assert_eq!(
                finished.reason().name(),
                "readiness",
                "iteration {iteration}: the readiness failure must remain primary: {finished:?}"
            );
            first.unwrap_or_else(|error| {
                panic!("iteration {iteration}: the readiness failure must be sampled: {error}")
            })
        });
        assert_eq!(
            first.reason().name(),
            "readiness",
            "iteration {iteration}: the first failure-bearing snapshot must carry readiness: \
             {first:?}"
        );
        assert_eq!(
            first.evidence().map(|evidence| evidence.batch),
            Some(BatchOutcome::Failed),
            "iteration {iteration}: the first failure snapshot must already carry the failed \
             batch: {first:?}"
        );
    }
}
