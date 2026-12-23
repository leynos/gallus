//! Metrics-recording tests for the browser adapter.
//!
//! `metrics::Key` names alone prove only that a metric was registered. This
//! test inspects the recorded values through a global debugging recorder, and
//! accounts for `metrics-util` snapshots draining counters, histograms and
//! gauges while keeping their keys registered.

use std::{collections::BTreeMap, path::PathBuf, sync::Arc, time::Duration};

use metrics_util::debugging::{DebugValue, DebuggingRecorder, Snapshotter};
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
    directory_tests::FakeDirectoryOps,
    fake::{FakeRunner, Mode},
    fixture::measure,
    table_tests::FakeProcessTable,
    well_formed,
};
use crate::{
    agent_browser::{
        AgentBrowserAdapter,
        AgentBrowserConfig,
        CaseRun,
        Support,
        admission::{Admission, OpenAdmission, SharedAdmission},
        fs::DirectoryOps,
        process::ProcessRunner,
        trace::SystemClock,
    },
    case::{CancellationToken, CaseStatus},
};

/// Raw recorded value associated with one metric key.
#[derive(Debug, Clone, PartialEq)]
enum RecordedValue {
    Counter(u64),
    Gauge(f64),
    Histogram(Vec<f64>),
}

/// The elapsed interval passed to the Python-equivalent expiry operation.
const PENDING_ELAPSED_MS: u32 = 4321;

/// Returns the values recorded for each metric name since the previous snapshot.
///
/// `metrics-util` drains counters to zero and clears histograms on snapshot,
/// so each returned value belongs to this case alone; registered keys with no
/// recorded data are absent from the map.
fn snapshot_values(snapshotter: &Snapshotter) -> BTreeMap<String, RecordedValue> {
    let mut values = BTreeMap::new();
    for (key, _, _, metric) in snapshotter.snapshot().into_vec() {
        let recorded = match metric {
            DebugValue::Counter(count) if count > 0 => RecordedValue::Counter(count),
            DebugValue::Gauge(gauge) => RecordedValue::Gauge(gauge.into_inner()),
            DebugValue::Histogram(samples) if !samples.is_empty() => {
                RecordedValue::Histogram(samples.into_iter().map(f64::from).collect())
            }
            _ => continue,
        };
        values.insert(key.key().name().to_owned(), recorded);
    }
    values
}

/// Builds the adapter used by the metrics sample.
fn recording_adapter(root: &TempDir) -> AgentBrowserAdapter {
    let runner = FakeRunner::new(Mode::WellFormed(well_formed()));
    let table = Arc::new(FakeProcessTable::new(Vec::new()));
    let config = AgentBrowserConfig::new(
        PathBuf::from("/usr/bin/agent-browser"),
        root.path().to_path_buf(),
    );
    AgentBrowserAdapter::with_support(
        config,
        Support {
            runner,
            processes: table,
            directories: Arc::new(FakeDirectoryOps::new(Vec::new())) as Arc<dyn DirectoryOps>,
            clock: Arc::new(SystemClock),
            admission: Arc::new(OpenAdmission),
        },
    )
}

/// Asserts that each named metric recorded a non-zero value in either form.
fn assert_nonzero(samples: &BTreeMap<String, RecordedValue>, expected: &[&str]) {
    for name in expected {
        assert!(
            samples.get(*name).is_some_and(|recorded| match recorded {
                RecordedValue::Counter(count) => *count >= 1,
                RecordedValue::Gauge(gauge) => *gauge > 0.0,
                RecordedValue::Histogram(values) => !values.is_empty(),
            }),
            "the adapter must record a non-zero value for {name}; samples={samples:?}"
        );
    }
}

/// Asserts that one named counter recorded at least one increment.
fn assert_counter(samples: &BTreeMap<String, RecordedValue>, name: &str) {
    assert!(
        matches!(
            samples.get(name),
            Some(RecordedValue::Counter(count)) if *count >= 1
        ),
        "the adapter must increment the counter {name}: {samples:?}"
    );
}

/// Asserts that one named histogram recorded at least one sample.
fn assert_histogram(samples: &BTreeMap<String, RecordedValue>, name: &str) {
    assert!(
        matches!(
            samples.get(name),
            Some(RecordedValue::Histogram(values)) if !values.is_empty()
        ),
        "the adapter must record the histogram {name}: {samples:?}"
    );
}

/// Asserts that one named histogram recorded a sample equal to `expected`.
fn assert_histogram_sample(samples: &BTreeMap<String, RecordedValue>, name: &str, expected: f64) {
    let Some(RecordedValue::Histogram(values)) = samples.get(name) else {
        panic!("the adapter must record the histogram {name}: {samples:?}");
    };
    assert!(
        values.contains(&expected),
        "the histogram {name} must record the real elapsed sample {expected}: {samples:?}"
    );
}

/// Asserts that one named gauge currently holds `expected`.
fn assert_gauge_value(samples: &BTreeMap<String, RecordedValue>, name: &str, expected: f64) {
    assert!(
        matches!(
            samples.get(name),
            Some(RecordedValue::Gauge(value)) if value.total_cmp(&expected).is_eq()
        ),
        "the gauge {name} must equal {expected}: {samples:?}"
    );
}

/// Asserts that a pre-lease cancellation records its terminal outcome.
fn assert_early_cancellation_is_counted(snapshotter: &Snapshotter, adapter: AgentBrowserAdapter) {
    let cancelled_token = CancellationToken::new();
    cancelled_token.cancel();
    let watcher = adapter.clone();
    let early = CaseRun::start(adapter, owned_request(), cancelled_token);
    let early_result = early.wait_completed_result();
    watcher.drain();
    assert_eq!(
        early_result.reason().name(),
        "cancelled",
        "a pre-lease cancellation must report cancellation: {early_result:?}"
    );
    let samples = snapshot_values(snapshotter);
    assert_counter(&samples, "gallus.browser.case.outcomes");
}

/// Asserts that pending expiry and cancellation requests record their metrics.
fn assert_pending_and_cancellation_are_counted(snapshotter: &Snapshotter) {
    let gated_root = TempDir::new().expect("the gated scratch root should exist");
    let gated_inner = FakeRunner::new(Mode::WellFormed(well_formed()));
    let (gate, reached, _release) = Gate::new(READINESS);
    let gated_runner: Arc<dyn ProcessRunner> = Arc::new(GatedRunner {
        inner: gated_inner,
        gate,
    });
    let pending_adapter = gated_adapter(
        gated_runner,
        Arc::new(OpenAdmission),
        short_config(&gated_root),
    );
    let pending_run = CaseRun::start(
        pending_adapter.clone(),
        owned_request(),
        CancellationToken::new(),
    );
    reached
        .recv_timeout(Duration::from_secs(5))
        .expect("the readiness stage must be reached before the pending wait");
    let elapsed = Duration::from_millis(u64::from(PENDING_ELAPSED_MS));
    let wait = pending_run.expire_wait(elapsed);
    pending_run.observer().pending_expiry(elapsed);
    let pending = crate::agent_browser::render_case_result(&pending_run, &wait.into_outcome());
    assert_eq!(
        pending.reason().name(),
        "cleanup",
        "a pending wait must report cleanup as primary: {pending:?}"
    );
    pending_run.cancel();
    pending_run.observer().cancellation_requested();
    let pending_result = pending_run.wait_completed_result();
    assert_eq!(
        pending_result.reason().name(),
        "cancelled",
        "the pending wait sample must finish after cancellation: {pending_result:?}"
    );
    pending_adapter.drain();
    let samples = snapshot_values(snapshotter);
    assert_nonzero(
        &samples,
        &[
            "gallus.browser.case.pending_expired",
            "gallus.browser.case.pending_wait_ms",
            "gallus.browser.case.cancellation_requests",
        ],
    );
    assert_histogram_sample(
        &samples,
        "gallus.browser.case.pending_wait_ms",
        f64::from(PENDING_ELAPSED_MS),
    );
}

/// Asserts the gauge returns to zero after the only outstanding supervisor
/// drains, without an intermediate snapshot resetting the debugging gauge.
fn assert_gauge_returns_to_zero_after_drain(snapshotter: &Snapshotter) {
    let root = TempDir::new().expect("the drain scratch root should exist");
    let inner = FakeRunner::new(Mode::WellFormed(well_formed()));
    let (gate, reached, release) = Gate::new(READINESS);
    let runner: Arc<dyn ProcessRunner> = Arc::new(GatedRunner { inner, gate });
    let adapter = gated_adapter(runner, Arc::new(OpenAdmission), short_config(&root));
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
    let after_drain = snapshot_values(snapshotter);
    assert_gauge_value(
        &after_drain,
        "gallus.browser.case.outstanding_supervisors",
        0.0,
    );
}

/// Asserts the gauge aggregates supervisors across adapters: after the rejected
/// adapter finishes, the held adapter keeps the gauge non-zero.
fn assert_gauge_aggregates_across_adapters(snapshotter: &Snapshotter) {
    let root = TempDir::new().expect("the shared scratch root should exist");
    let admission = Arc::new(SharedAdmission::default());
    let inner = FakeRunner::new(Mode::WellFormed(well_formed()));
    let (gate, reached, release) = Gate::new(READINESS);
    let held_runner: Arc<dyn ProcessRunner> = Arc::new(GatedRunner { inner, gate });
    let held = gated_adapter(
        held_runner,
        Arc::clone(&admission) as Arc<dyn Admission>,
        short_config(&root),
    );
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
    let while_held = snapshot_values(snapshotter);
    assert_gauge_value(
        &while_held,
        "gallus.browser.case.outstanding_supervisors",
        1.0,
    );
    drop(release);
    let finished = held_run.wait_completed_result();
    assert_eq!(
        finished.status(),
        CaseStatus::Passed,
        "the held case must pass after its gate is released: {finished:?}"
    );
    drain_guard.drain();
}

/// A passing case records non-zero counter and histogram samples on every
/// expected metric, and cancellation paths record their own bounded signals.
#[test]
fn the_adapter_records_nonzero_metric_values() {
    let debugging = DebuggingRecorder::new();
    let snapshotter = debugging.snapshotter();
    // Install a global recorder: the supervisor runs metrics on its own thread,
    // and a thread-local recorder would miss them. Nextest isolates this test
    // in its own process, so the snapshot sees only this case's samples.
    debugging
        .install()
        .expect("no other test installs a global metrics recorder");
    let root = TempDir::new().expect("the scratch root should exist");
    let adapter = recording_adapter(&root);
    let result = measure(&adapter);
    assert_eq!(
        result.status(),
        CaseStatus::Passed,
        "the metrics sample must complete a passing case"
    );
    let samples = snapshot_values(&snapshotter);
    assert_nonzero(
        &samples,
        &[
            "gallus.browser.case.outcomes",
            "gallus.browser.case.duration_ms",
            "gallus.browser.batch.duration_ms",
            "gallus.browser.cleanup.duration_ms",
        ],
    );
    assert_counter(&samples, "gallus.browser.case.outcomes");
    assert_histogram(&samples, "gallus.browser.case.duration_ms");
    let _before_early = snapshot_values(&snapshotter);
    assert_early_cancellation_is_counted(&snapshotter, adapter);
    let _before_pending = snapshot_values(&snapshotter);
    assert_pending_and_cancellation_are_counted(&snapshotter);
    assert_gauge_returns_to_zero_after_drain(&snapshotter);
    assert_gauge_aggregates_across_adapters(&snapshotter);
}
