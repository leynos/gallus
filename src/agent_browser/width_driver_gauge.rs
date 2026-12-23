//! Metrics-recording tests for the outstanding-supervisor gauge.
//!
//! Each scenario runs in an isolated child test process so its global
//! debugging recorder is never shared with parallel tests. The scenarios check
//! drain-to-zero, aggregation across adapters, paired recorder identity for a
//! registration resolved under a local recorder, and the defined late-recorder
//! behaviour.

use std::{
    sync::{Arc, mpsc},
    time::Duration,
};

use metrics_util::debugging::DebuggingRecorder;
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
    metrics::{RecordedValue, run_isolated_children, snapshot_values},
    well_formed,
};
use crate::{
    agent_browser::{
        AgentBrowserAdapter,
        CaseRun,
        admission::{Admission, OpenAdmission, SharedAdmission},
        drain::Outstanding,
        process::ProcessRunner,
    },
    case::{CancellationToken, CaseStatus},
};

/// The unlabelled gauge recording outstanding supervisors across adapters.
const OUTSTANDING_GAUGE: &str = "gallus.browser.case.outstanding_supervisors";

/// Asserts that one named gauge holds `expected`.
fn assert_gauge_value(samples: &std::collections::BTreeMap<String, RecordedValue>, expected: f64) {
    assert!(
        matches!(
            samples.get(OUTSTANDING_GAUGE),
            Some(RecordedValue::Gauge(value)) if value.total_cmp(&expected).is_eq()
        ),
        "the gauge {OUTSTANDING_GAUGE} must equal {expected}: {samples:?}"
    );
}

/// Builds a gated readiness adapter and its gate handles.
fn gated_case_adapter(
    root: &TempDir,
    admission: Arc<dyn Admission>,
) -> (AgentBrowserAdapter, mpsc::Receiver<()>, mpsc::Sender<()>) {
    let inner = FakeRunner::new(Mode::WellFormed(well_formed()));
    let (gate, reached, release) = Gate::new(READINESS);
    let runner: Arc<dyn ProcessRunner> = Arc::new(GatedRunner { inner, gate });
    (
        gated_adapter(runner, admission, short_config(root)),
        reached,
        release,
    )
}

/// Asserts the gauge returns to zero after the only outstanding supervisor
/// drains, without an intermediate snapshot resetting the debugging gauge.
fn gauge_returns_to_zero_after_drain() {
    let debugging = DebuggingRecorder::new();
    let snapshotter = debugging.snapshotter();
    debugging
        .install()
        .expect("no other test installs a global metrics recorder");
    let root = TempDir::new().expect("the drain scratch root should exist");
    let (adapter, reached, release) = gated_case_adapter(&root, Arc::new(OpenAdmission));
    let drain_guard = adapter.drain_guard();
    let run = CaseRun::start(adapter, owned_request(), CancellationToken::new());
    reached
        .recv_timeout(Duration::from_secs(5))
        .expect("the drain readiness stage must be reached");
    drop(release);
    let finished = run.wait_completed_result();
    assert_eq!(
        finished.status(),
        CaseStatus::Passed,
        "the drain sample must pass after its gate is released: {finished:?}"
    );
    drain_guard.drain();
    let after_drain = snapshot_values(&snapshotter);
    assert_gauge_value(&after_drain, 0.0);
}

/// Asserts the gauge aggregates supervisors across adapters: after the rejected
/// adapter finishes, the held adapter keeps the gauge non-zero.
fn gauge_aggregates_across_adapters() {
    let debugging = DebuggingRecorder::new();
    let snapshotter = debugging.snapshotter();
    debugging
        .install()
        .expect("no other test installs a global metrics recorder");
    let root = TempDir::new().expect("the shared scratch root should exist");
    let admission = Arc::new(SharedAdmission::default());
    let (held, reached, release) =
        gated_case_adapter(&root, Arc::clone(&admission) as Arc<dyn Admission>);
    let rejected_runner = FakeRunner::new(Mode::WellFormed(well_formed()));
    let rejected = gated_adapter(
        rejected_runner as Arc<dyn ProcessRunner>,
        Arc::clone(&admission) as Arc<dyn Admission>,
        short_config(&root),
    );
    let drain_guard = held.drain_guard();
    let held_run = CaseRun::start(held.clone(), owned_request(), CancellationToken::new());
    reached
        .recv_timeout(Duration::from_secs(5))
        .expect("the held readiness stage must be reached");
    let rejected_result = measure_on(&rejected);
    assert_eq!(
        rejected_result.reason().name(),
        "busy",
        "a second adapter must be rejected while the first holds admission: {rejected_result:?}"
    );
    // Drain only the rejected adapter so its registration drop is observed;
    // the held adapter must keep the aggregate gauge non-zero.
    rejected.drain();
    let while_held = snapshot_values(&snapshotter);
    assert_gauge_value(&while_held, 1.0);
    drop(release);
    let finished = held_run.wait_completed_result();
    assert_eq!(
        finished.status(),
        CaseStatus::Passed,
        "the held case must pass after its gate is released: {finished:?}"
    );
    drain_guard.drain();
}

/// Asserts registration and drop use the same recorder when registration sees
/// a thread-local recorder and drop runs on another thread without it.
fn local_recorder_pairs_gauge_updates() {
    let outstanding = Arc::new(Outstanding::default());
    let recorder = DebuggingRecorder::new();
    let snapshotter = recorder.snapshotter();
    let registration = metrics::with_local_recorder(&recorder, || outstanding.register());
    std::thread::spawn(move || drop(registration))
        .join()
        .expect("the registration drop thread should finish");
    let samples = snapshot_values(&snapshotter);
    assert_gauge_value(&samples, 0.0);
}

/// Defines late-installation behaviour: a recorder installed after registration
/// never observes a decrement from that registration, while registrations made
/// after installation are paired normally.
fn late_recorder_ignores_pending_registration() {
    let outstanding = Arc::new(Outstanding::default());
    let registration = outstanding.register();
    let debugging = DebuggingRecorder::new();
    let snapshotter = debugging.snapshotter();
    debugging
        .install()
        .expect("no other test installs a global metrics recorder");
    drop(registration);
    let after_late_install = snapshot_values(&snapshotter);
    assert!(
        !after_late_install.contains_key(OUTSTANDING_GAUGE),
        "a recorder installed after registration must not observe a lone decrement: \
         {after_late_install:?}"
    );
    let paired = outstanding.register();
    drop(paired);
    let paired_samples = snapshot_values(&snapshotter);
    assert_gauge_value(&paired_samples, 0.0);
}

/// The gauge returns to zero after drain, aggregates across adapters, and pairs
/// each registration with the recorder that accepted it.
#[test]
fn the_outstanding_supervisor_gauge_tracks_registrations() {
    run_isolated_children(&[
        "agent_browser::width_driver::gauge::gauge_zero_after_drain_isolated_child",
        "agent_browser::width_driver::gauge::gauge_aggregate_isolated_child",
        "agent_browser::width_driver::gauge::gauge_local_recorder_isolated_child",
        "agent_browser::width_driver::gauge::gauge_late_recorder_isolated_child",
    ]);
}

#[test]
#[ignore = "isolated child scenario for the_outstanding_supervisor_gauge_tracks_registrations"]
fn gauge_zero_after_drain_isolated_child() { gauge_returns_to_zero_after_drain(); }

#[test]
#[ignore = "isolated child scenario for the_outstanding_supervisor_gauge_tracks_registrations"]
fn gauge_aggregate_isolated_child() { gauge_aggregates_across_adapters(); }

#[test]
#[ignore = "isolated child scenario for the_outstanding_supervisor_gauge_tracks_registrations"]
fn gauge_local_recorder_isolated_child() { local_recorder_pairs_gauge_updates(); }

#[test]
#[ignore = "isolated child scenario for the_outstanding_supervisor_gauge_tracks_registrations"]
fn gauge_late_recorder_isolated_child() { late_recorder_ignores_pending_registration(); }
