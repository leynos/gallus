//! Gated launch-deadline tests for dispatch and lease acquisition.
//!
//! These tests hold dispatch at admission and hold the first deadline read
//! after a real lease directory exists, advancing the injected clock past the
//! whole-case budget before releasing each gate. The supervisor must reject the
//! expired launch without spawning a measurement stage, while a held lease is
//! still cleaned up and its ownership verified.

use std::{
    path::Path,
    sync::{Arc, mpsc},
    time::Duration,
};

use tempfile::TempDir;

use super::{
    cancel_support::{measure_on, owned_request, short_config},
    deadline_support::{GatedAdmission, LeaseGateClock, ManualClock},
    fake::{FakeRunner, Mode},
    support::{FakeProcessTable, GateRelease},
};
use crate::{
    agent_browser::{
        AgentBrowserAdapter,
        CaseRun,
        Support,
        admission::{Admission, SharedAdmission},
        fs::SystemDirectoryOps,
        process::ProcessRunner,
        trace::Clock,
    },
    case::{BatchOutcome, CancellationToken, CaseStatus, MeasurementOutcome},
};

struct ExpiredLaunch<'a> {
    run: &'a CaseRun,
    outcome: &'a MeasurementOutcome,
    runner: &'a FakeRunner,
    shared: &'a SharedAdmission,
    root: &'a Path,
}

impl ExpiredLaunch<'_> {
    fn assert_timeout(&self) {
        let result = super::super::render_case_result(self.run, self.outcome);
        assert_eq!(
            result.reason().name(),
            "timeout",
            "a launch past the deadline must time out: {result:?}"
        );
        assert_eq!(
            result.reason().detail(),
            Some("dispatch"),
            "the timeout must name the pre-launch dispatch phase: {result:?}"
        );
    }

    fn assert_no_lease(&self) {
        self.assert_timeout();
        assert!(
            self.outcome.evidence.is_none() && self.outcome.cleanup.is_none(),
            "an expired dispatch must acquire no lease and record no cleanup: {:?}",
            self.outcome
        );
        assert!(
            self.runner.records().is_empty(),
            "an expired dispatch must launch no stage: {:?}",
            self.runner.records()
        );
        assert!(
            self.shared.try_acquire().is_some(),
            "an expired dispatch must release admission"
        );
        assert!(
            super::fake::is_empty(self.root),
            "an expired dispatch must leave no case directory"
        );
    }

    fn assert_cleaned_lease(&self) {
        self.assert_timeout();
        let evidence = self
            .outcome
            .evidence
            .as_ref()
            .expect("the acquired lease must publish its evidence");
        assert_eq!(
            evidence.batch,
            BatchOutcome::Unobserved,
            "the expired lease must keep an unobserved batch: {:?}",
            self.outcome
        );
        assert!(
            self.outcome.cleanup.is_none() && !self.run.has_unverified_cleanup(),
            "cleanup must verify the lease without a session to close: {:?}",
            self.outcome
        );
        assert!(
            self.runner.records().is_empty(),
            "an expired lease must launch no stage or close child: {:?}",
            self.runner.records()
        );
        assert!(
            super::fake::is_empty(self.root),
            "the expired lease directories must be removed"
        );
        assert!(
            self.shared.try_acquire().is_some(),
            "the verified expired lease must release admission"
        );
    }
}

#[test]
fn a_gated_dispatch_past_the_deadline_launches_no_lease_or_stage() {
    let root = TempDir::new().expect("the scratch root should exist");
    let runner = FakeRunner::new(Mode::WellFormed(super::well_formed()));
    let shared = Arc::new(SharedAdmission::default());
    let (reached_tx, reached_rx) = mpsc::channel();
    let (release_tx, release_rx) = mpsc::channel();
    let admission = Arc::new(GatedAdmission::new(
        Arc::clone(&shared),
        reached_tx,
        release_rx,
    ));
    let clock = Arc::new(ManualClock::new());
    let adapter = AgentBrowserAdapter::with_support(
        short_config(&root),
        Support {
            runner: Arc::clone(&runner) as Arc<dyn ProcessRunner>,
            processes: Arc::new(FakeProcessTable::new(Vec::new())),
            directories: Arc::new(SystemDirectoryOps),
            clock: Arc::clone(&clock) as Arc<dyn Clock>,
            admission: admission as Arc<dyn Admission>,
        },
    );
    let started = adapter.now();
    let run = CaseRun::start_at(adapter, owned_request(), CancellationToken::new(), started);
    reached_rx
        .recv_timeout(Duration::from_secs(5))
        .expect("the gated dispatch must reach the admission boundary");
    let mut release = GateRelease::new(release_tx);
    clock.advance(Duration::from_secs(1));
    let waited = run.wait_until_since(started, Duration::from_millis(400));
    assert!(
        waited.expired_after().is_some(),
        "the caller wait must expire while dispatch is gated: {:?}",
        waited.outcome()
    );
    assert!(
        waited
            .outcome()
            .cleanup
            .as_ref()
            .is_some_and(|failure| failure.to_string().contains("cleanup is still pending")),
        "the expired dispatch wait must report pending ownership: {:?}",
        waited.outcome()
    );
    release.send();
    let outcome = run.wait_completed();

    ExpiredLaunch {
        run: &run,
        outcome: &outcome,
        runner: &runner,
        shared: &shared,
        root: root.path(),
    }
    .assert_no_lease();
}

#[test]
fn a_gated_lease_past_the_deadline_launches_no_stage() {
    let root = TempDir::new().expect("the scratch root should exist");
    let runner = FakeRunner::new(Mode::WellFormed(super::well_formed()));
    let shared = Arc::new(SharedAdmission::default());
    let (reached_tx, reached_rx) = mpsc::channel();
    let (release_tx, release_rx) = mpsc::channel();
    let clock = Arc::new(LeaseGateClock::new(
        root.path().to_path_buf(),
        reached_tx,
        release_rx,
        Duration::from_hours(1),
    ));
    let adapter = AgentBrowserAdapter::with_support(
        short_config(&root),
        Support {
            runner: Arc::clone(&runner) as Arc<dyn ProcessRunner>,
            processes: Arc::new(FakeProcessTable::new(Vec::new())),
            directories: Arc::new(SystemDirectoryOps),
            clock: Arc::clone(&clock) as Arc<dyn Clock>,
            admission: Arc::clone(&shared) as Arc<dyn Admission>,
        },
    );
    let run = CaseRun::start(adapter.clone(), owned_request(), CancellationToken::new());
    reached_rx
        .recv_timeout(Duration::from_secs(5))
        .expect("the lease must exist before the gated deadline read completes");
    let mut release = GateRelease::new(release_tx);
    assert!(
        run.generation().is_some(),
        "the lease generation must be published before the gated deadline read"
    );
    assert!(
        !super::fake::is_empty(root.path()),
        "the real lease directory must exist while its deadline read is gated"
    );
    assert!(
        runner.records().is_empty(),
        "no stage may launch before the gated post-lease deadline check"
    );
    release.send();
    let outcome = run.wait_completed();

    ExpiredLaunch {
        run: &run,
        outcome: &outcome,
        runner: &runner,
        shared: &shared,
        root: root.path(),
    }
    .assert_cleaned_lease();
    let follow_up = measure_on(&adapter);
    assert_eq!(
        follow_up.status(),
        CaseStatus::Passed,
        "the slot must be reusable after the expired lease is cleaned up: {follow_up:?}"
    );
}
