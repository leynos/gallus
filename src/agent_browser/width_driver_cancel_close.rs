//! Cancellation-capped close timeout tests.
//!
//! These tests prove that a close stopped by an already-requested cancellation
//! is not itself a cleanup failure when the survivor scan verifies the slot,
//! while a surviving owned process or an ordinary timed-out close still
//! quarantines the slot.

use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use tempfile::TempDir;

use super::{
    cancel_support::{
        Gate,
        GatedRunner,
        READINESS,
        gated_adapter,
        measure_on,
        owned_request,
        short_config,
    },
    fake::{FakeRunner, Mode},
    table_tests::FakeProcessTable,
};
use crate::{
    agent_browser::{
        AgentBrowserAdapter,
        CaseRun,
        OwnershipScan,
        Support,
        admission::OpenAdmission,
        fs::SystemDirectoryOps,
        process::{ProcessOutput, ProcessRunner, ProcessSpec},
        trace::SystemClock,
    },
    case::{CancellationToken, CaseStatus, MeasurementFailure},
};

/// A runner that reports a capped close timeout when the cleanup has already
/// dropped its cancellation token after a cancellation request.
struct CappedCloseTimeoutRunner {
    inner: Arc<dyn ProcessRunner>,
    timed_out: Arc<AtomicBool>,
}

impl ProcessRunner for CappedCloseTimeoutRunner {
    fn run(&self, spec: &ProcessSpec) -> Result<ProcessOutput, MeasurementFailure> {
        if super::support::stage_of(spec) == "close" && spec.cancellation.is_none() {
            self.timed_out.store(true, Ordering::Relaxed);
            return Err(MeasurementFailure::Timeout {
                phase: "batch".to_owned(),
            });
        }
        self.inner.run(spec)
    }
}

/// A runner whose graceful close always times out, modelling a close that is
/// not bounded by an already-requested cancellation.
struct CloseTimeoutRunner {
    inner: Arc<FakeRunner>,
}

impl ProcessRunner for CloseTimeoutRunner {
    fn run(&self, spec: &ProcessSpec) -> Result<ProcessOutput, MeasurementFailure> {
        if super::support::stage_of(spec) == "close" {
            return Err(MeasurementFailure::Timeout {
                phase: "batch".to_owned(),
            });
        }
        self.inner.run(spec)
    }
}

#[tracing_test::traced_test]
#[test]
fn a_cancelled_close_timeout_lets_the_survivor_scan_release_the_slot() {
    let root = TempDir::new().expect("the scratch root should exist");
    let inner = FakeRunner::new(Mode::WellFormed(super::well_formed()));
    let (gate, reached, release) = Gate::new(READINESS);
    let gated: Arc<dyn ProcessRunner> = Arc::new(GatedRunner {
        inner: Arc::clone(&inner),
        gate,
    });
    let timed_out = Arc::new(AtomicBool::new(false));
    let runner: Arc<dyn ProcessRunner> = Arc::new(CappedCloseTimeoutRunner {
        inner: gated,
        timed_out: Arc::clone(&timed_out),
    });
    let adapter = gated_adapter(runner, Arc::new(OpenAdmission), short_config(&root));
    let token = CancellationToken::new();
    let run = CaseRun::start(adapter.clone(), owned_request(), token.clone());
    reached
        .recv_timeout(Duration::from_secs(5))
        .expect("the readiness stage must be reached");
    token.cancel();
    let finished = run.wait_completed_result();
    assert!(
        timed_out.load(Ordering::Relaxed),
        "the already-cancelled cleanup must have hit the capped close timeout"
    );
    assert_eq!(
        finished.reason().name(),
        "cancelled",
        "the clean survivor scan must leave cancellation as the primary reason: {finished:?}"
    );
    assert!(
        logs_contain("browser close reached the cancellation cap; survivor scan decides cleanup"),
        "a capped close timeout must emit a bounded cleanup event"
    );
    assert!(
        !finished
            .subordinate()
            .iter()
            .any(|reason| reason.name() == "cleanup"),
        "a clean survivor scan must clear the capped close timeout: {finished:?}"
    );
    drop(release);
    let next = measure_on(&adapter);
    assert_eq!(
        next.status(),
        CaseStatus::Passed,
        "a clean survivor scan after a capped close timeout must leave the slot reusable: {next:?}"
    );
    assert!(
        super::fake::is_empty(root.path()),
        "the capped close timeout case must remove its scratch root"
    );
}

#[test]
fn a_cancelled_close_timeout_quarantines_while_a_survivor_remains() {
    let root = TempDir::new().expect("the scratch root should exist");
    let inner = FakeRunner::new(Mode::WellFormed(super::well_formed()));
    let (gate, reached, _release) = Gate::new(READINESS);
    let gated: Arc<dyn ProcessRunner> = Arc::new(GatedRunner {
        inner: Arc::clone(&inner),
        gate,
    });
    let timed_out = Arc::new(AtomicBool::new(false));
    let runner: Arc<dyn ProcessRunner> = Arc::new(CappedCloseTimeoutRunner {
        inner: gated,
        timed_out: Arc::clone(&timed_out),
    });
    let table = Arc::new(FakeProcessTable::new(vec![
        Ok(FakeProcessTable::owned(vec![42])),
        Ok(FakeProcessTable::owned(vec![42])),
    ]));
    let adapter = AgentBrowserAdapter::with_support(
        short_config(&root),
        Support {
            runner,
            processes: table,
            directories: Arc::new(SystemDirectoryOps),
            clock: Arc::new(SystemClock),
            admission: Arc::new(OpenAdmission),
        },
    );
    let token = CancellationToken::new();
    let run = CaseRun::start(adapter.clone(), owned_request(), token.clone());
    reached
        .recv_timeout(Duration::from_secs(5))
        .expect("the readiness stage must be reached");
    token.cancel();
    let finished = run.wait_completed_result();
    assert!(
        timed_out.load(Ordering::Relaxed),
        "the already-cancelled cleanup must have hit the capped close timeout"
    );
    assert!(
        finished
            .subordinate()
            .iter()
            .any(|reason| reason.name() == "cleanup"),
        "a surviving owned process must retain the cleanup failure: {finished:?}"
    );
    let next = measure_on(&adapter);
    assert_eq!(
        next.reason().name(),
        "quarantined",
        "an unconfirmed survivor after a capped close timeout must quarantine the slot: {next:?}"
    );
}

#[test]
fn a_cancelled_close_timeout_quarantines_an_unverified_process() {
    let root = TempDir::new().expect("the scratch root should exist");
    let inner = FakeRunner::new(Mode::WellFormed(super::well_formed()));
    let (gate, reached, _release) = Gate::new(READINESS);
    let gated: Arc<dyn ProcessRunner> = Arc::new(GatedRunner {
        inner: Arc::clone(&inner),
        gate,
    });
    let timed_out = Arc::new(AtomicBool::new(false));
    let runner: Arc<dyn ProcessRunner> = Arc::new(CappedCloseTimeoutRunner {
        inner: gated,
        timed_out: Arc::clone(&timed_out),
    });
    let table = Arc::new(FakeProcessTable::new(vec![Ok(OwnershipScan {
        owned: Vec::new(),
        unverified: vec![99],
    })]));
    let observed_table = Arc::clone(&table);
    let adapter = AgentBrowserAdapter::with_support(
        short_config(&root),
        Support {
            runner,
            processes: table,
            directories: Arc::new(SystemDirectoryOps),
            clock: Arc::new(SystemClock),
            admission: Arc::new(OpenAdmission),
        },
    );
    let token = CancellationToken::new();
    let run = CaseRun::start(adapter.clone(), owned_request(), token.clone());
    reached
        .recv_timeout(Duration::from_secs(5))
        .expect("the readiness stage must be reached");
    token.cancel();
    let finished = run.wait_completed_result();
    assert!(
        observed_table.terminated().is_empty(),
        "cleanup must never terminate an unverified process: {:?}",
        observed_table.terminated()
    );
    assert!(
        run.has_unverified_cleanup(),
        "an unverified survivor must be reported for later pool close"
    );
    assert!(
        timed_out.load(Ordering::Relaxed),
        "the already-cancelled cleanup must have hit the capped close timeout"
    );
    assert!(
        finished
            .subordinate()
            .iter()
            .any(|reason| reason.name() == "cleanup"),
        "an unverified process must retain the cleanup failure: {finished:?}"
    );
    let next = measure_on(&adapter);
    assert_eq!(
        next.reason().name(),
        "quarantined",
        "an unverified process after a capped close timeout must quarantine the slot: {next:?}"
    );
}

#[test]
fn a_close_timeout_without_cancellation_remains_a_cleanup_failure() {
    let root = TempDir::new().expect("the scratch root should exist");
    let inner = FakeRunner::new(Mode::WellFormed(super::well_formed()));
    let adapter = gated_adapter(
        Arc::new(CloseTimeoutRunner { inner }),
        Arc::new(OpenAdmission),
        short_config(&root),
    );
    let result = measure_on(&adapter);
    assert_eq!(
        result.reason().name(),
        "cleanup",
        "an ordinary timed-out close must remain a cleanup failure: {result:?}"
    );
    let next = measure_on(&adapter);
    assert_eq!(
        next.reason().name(),
        "quarantined",
        "an ordinary timed-out close must still quarantine the slot: {next:?}"
    );
}
