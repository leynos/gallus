//! Metrics-recording tests for the browser adapter.
//!
//! `metrics::Key` names alone prove only that a metric was registered. This
//! test inspects the recorded values through a global debugging recorder, and
//! accounts for `metrics-util` snapshots draining counters and histograms while
//! keeping their keys registered.

use std::{collections::BTreeMap, path::PathBuf, sync::Arc};

use metrics_util::debugging::{DebugValue, DebuggingRecorder, Snapshotter};
use tempfile::TempDir;

use super::{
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
        Support,
        admission::OpenAdmission,
        fs::DirectoryOps,
        trace::SystemClock,
    },
    case::CaseStatus,
};

/// Raw recorded value associated with one metric key.
#[derive(Debug, Clone, PartialEq)]
enum RecordedValue {
    Counter(u64),
    Histogram(usize),
}

/// Returns the values recorded for each metric name since the previous snapshot.
///
/// `metrics-util` drains counters to zero and clears histograms on snapshot,
/// so each returned value belongs to this case alone; registered keys with no
/// recorded data are absent from the map.
fn snapshot_values(snapshotter: &Snapshotter) -> BTreeMap<String, RecordedValue> {
    let mut values = BTreeMap::new();
    for (key, _, _, value) in snapshotter.snapshot().into_vec() {
        let recorded = match value {
            DebugValue::Counter(count) if count > 0 => RecordedValue::Counter(count),
            DebugValue::Histogram(samples) if !samples.is_empty() => {
                RecordedValue::Histogram(samples.len())
            }
            _ => continue,
        };
        values.insert(key.key().name().to_owned(), recorded);
    }
    values
}

/// A passing case records non-zero counter and histogram samples on every
/// expected metric.
#[test]
fn the_adapter_records_nonzero_metric_values() {
    let debugging = DebuggingRecorder::new();
    let snapshotter = debugging.snapshotter();
    let root = TempDir::new().expect("the scratch root should exist");
    let runner = FakeRunner::new(Mode::WellFormed(well_formed()));
    let table = Arc::new(FakeProcessTable::new(Vec::new()));
    let config = AgentBrowserConfig::new(
        PathBuf::from("/usr/bin/agent-browser"),
        root.path().to_path_buf(),
    );
    let adapter = AgentBrowserAdapter::with_support(
        config,
        Support {
            runner,
            processes: table,
            directories: Arc::new(FakeDirectoryOps::new(Vec::new())) as Arc<dyn DirectoryOps>,
            clock: Arc::new(SystemClock),
            admission: Arc::new(OpenAdmission),
        },
    );
    // Install a global recorder: the supervisor runs metrics on its own thread,
    // and a thread-local recorder would miss them. Nextest isolates this test
    // in its own process, so the snapshot sees only this case's samples.
    debugging
        .install()
        .expect("no other test installs a global metrics recorder");
    let result = measure(&adapter);
    assert_eq!(
        result.status(),
        CaseStatus::Passed,
        "the metrics sample must complete a passing case"
    );
    let samples = snapshot_values(&snapshotter);
    for expected in [
        "gallus.browser.case.outcomes",
        "gallus.browser.case.duration_ms",
        "gallus.browser.batch.duration_ms",
        "gallus.browser.cleanup.duration_ms",
    ] {
        assert!(
            samples.get(expected).is_some_and(|value| match value {
                RecordedValue::Counter(count) => *count >= 1,
                RecordedValue::Histogram(count) => *count >= 1,
            }),
            "the adapter must record a non-zero value for {expected}; samples={samples:?}"
        );
    }
    assert!(
        matches!(
            samples.get("gallus.browser.case.outcomes"),
            Some(RecordedValue::Counter(count)) if *count >= 1
        ),
        "the adapter must increment the case outcome counter: {samples:?}"
    );
    assert!(
        matches!(
            samples.get("gallus.browser.case.duration_ms"),
            Some(RecordedValue::Histogram(count)) if *count >= 1
        ),
        "the adapter must record the case duration histogram: {samples:?}"
    );
}
