//! Gated launch-deadline tests for dispatch and lease acquisition.
//!
//! These tests hold dispatch at admission and hold the first deadline read
//! after a real lease directory exists, advancing the injected clock past the
//! whole-case budget before releasing each gate. The supervisor must reject the
//! expired launch without spawning a measurement stage, while a held lease is
//! still cleaned up and its ownership verified.

use std::{
    path::{Path, PathBuf},
    sync::{Arc, Mutex, mpsc},
    time::Duration,
};

use cap_std::{
    ambient_authority,
    fs::{Dir, Permissions, PermissionsExt as _},
};
use rstest::rstest;
use tempfile::TempDir;

use super::{
    cancel_support::{measure_on, owned_request, short_config},
    deadline_support::{GatedAdmission, LeaseGateClock, ManualClock},
    fake::{FakeRunner, Mode},
    support::{FakeProcessTable, GateRelease, GatedSystemRunner},
};
use crate::{
    agent_browser::{
        AgentBrowserAdapter,
        CaseRun,
        Support,
        admission::{Admission, SharedAdmission},
        fs::SystemDirectoryOps,
        process::{ProcessRunner, SystemRunner},
        trace::Clock,
    },
    case::{BatchOutcome, CancellationToken, CaseStatus, MeasurementFailure, MeasurementOutcome},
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

/// Writes a marker CLI that proves whether a stage child ever launched.
fn write_marker_cli(fixture: &TempDir, marker: &Path) -> PathBuf {
    let directory = Dir::open_ambient_dir(fixture.path(), ambient_authority())
        .expect("the fixture directory should open");
    let escaped = marker.to_string_lossy().replace('\'', "'\\''");
    directory
        .write(
            "marker-cli",
            format!("#!/bin/sh\nprintf spawned > '{escaped}'\n"),
        )
        .expect("the marker CLI should be writable");
    directory
        .set_permissions("marker-cli", Permissions::from_mode(0o755))
        .expect("the marker CLI should be executable");
    fixture.path().join("marker-cli")
}

struct GatedLaunchFixture {
    root: TempDir,
    _fixture: TempDir,
    marker: PathBuf,
    clock: Arc<ManualClock>,
    shared: Arc<SharedAdmission>,
    reached: mpsc::Receiver<()>,
    release: mpsc::Sender<()>,
    run: CaseRun,
    token: CancellationToken,
}

/// Builds a real-runner stage launch held at its first invocation gate.
fn gated_launch_fixture(token: CancellationToken) -> GatedLaunchFixture {
    let root = TempDir::new().expect("the scratch root should exist");
    let fixture = TempDir::new().expect("the fixture root should exist");
    let marker = fixture.path().join("spawned");
    let executable = write_marker_cli(&fixture, &marker);
    let mut config = short_config(&root);
    config.executable = executable;
    let clock = Arc::new(ManualClock::new());
    let shared = Arc::new(SharedAdmission::default());
    let (reached_tx, reached_rx) = mpsc::channel();
    let (release_tx, release_rx) = mpsc::channel();
    let runner = Arc::new(GatedSystemRunner {
        inner: SystemRunner::new(Arc::clone(&clock) as Arc<dyn Clock>),
        reached: reached_tx,
        release: Mutex::new(Some(release_rx)),
    });
    let adapter = AgentBrowserAdapter::with_support(
        config,
        Support {
            runner: Arc::clone(&runner) as Arc<dyn ProcessRunner>,
            processes: Arc::new(FakeProcessTable::new(Vec::new())),
            directories: Arc::new(SystemDirectoryOps),
            clock: Arc::clone(&clock) as Arc<dyn Clock>,
            admission: Arc::clone(&shared) as Arc<dyn Admission>,
        },
    );
    let started = adapter.now();
    let run = CaseRun::start_at(adapter, owned_request(), token.clone(), started);
    GatedLaunchFixture {
        root,
        _fixture: fixture,
        marker,
        clock,
        shared,
        reached: reached_rx,
        release: release_tx,
        run,
        token,
    }
}

/// Asserts a rejected stage launch started nothing and still cleaned up.
fn assert_stage_launch_rejected(
    marker: &Path,
    root: &TempDir,
    shared: &SharedAdmission,
    outcome: &MeasurementOutcome,
) {
    assert!(
        !marker.exists(),
        "a rejected stage launch must not spawn the executable: {}",
        marker.display()
    );
    assert!(
        super::fake::is_empty(root.path()),
        "cleanup must still remove the rejected lease's scratch directory"
    );
    assert!(
        shared.try_acquire().is_some(),
        "cleanup must release admission after the rejected stage launch"
    );
    assert!(
        outcome.cleanup.is_none(),
        "no measurement child launched, so cleanup must not invent a failure: {outcome:?}"
    );
}

/// How a gated stage launch is rejected before it starts any child.
#[derive(Clone, Copy)]
enum StageRejection {
    Deadline,
    Cancelled,
}

/// Applies the rejection to a gated stage launch fixture before release.
fn reject_stage_launch(rejection: StageRejection, clock: &ManualClock, token: &CancellationToken) {
    match rejection {
        StageRejection::Deadline => clock.advance(Duration::from_secs(1)),
        StageRejection::Cancelled => token.cancel(),
    }
}

/// Asserts the rejection's failure matches the expected pre-launch outcome.
fn assert_rejection_failure(rejection: StageRejection, outcome: &MeasurementOutcome) {
    match rejection {
        StageRejection::Deadline => assert!(
            matches!(
                outcome.failure.as_ref(),
                Some(MeasurementFailure::Timeout { phase }) if phase == "batch"
            ),
            "the expired stage launch must report a batch timeout: {outcome:?}"
        ),
        StageRejection::Cancelled => assert!(
            matches!(
                outcome.failure.as_ref(),
                Some(MeasurementFailure::Cancelled {
                    batch: BatchOutcome::Unobserved
                })
            ),
            "a cancellation before release must outrank timeout: {outcome:?}"
        ),
    }
}

#[rstest]
#[case(StageRejection::Deadline)]
#[case(StageRejection::Cancelled)]
fn a_gated_stage_launch_rejected_before_release_starts_no_child_and_still_cleans_up(
    #[case] rejection: StageRejection,
) {
    let GatedLaunchFixture {
        root,
        _fixture,
        marker,
        clock,
        shared,
        reached,
        release: release_sender,
        run,
        token,
    } = gated_launch_fixture(CancellationToken::new());
    reached
        .recv_timeout(Duration::from_secs(5))
        .expect("the first stage must reach the launch gate");
    let mut release = GateRelease::new(release_sender);
    reject_stage_launch(rejection, &clock, &token);
    release.send();
    let outcome = run.wait_completed();

    assert_stage_launch_rejected(&marker, &root, &shared, &outcome);
    assert_rejection_failure(rejection, &outcome);
}
