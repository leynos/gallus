//! One-shot telemetry panic regression tests for supervisor ownership.
//!
//! These scenarios inject a single panic into a telemetry callback after a
//! case's cleanup fails ownership verification. The supervisor must preserve
//! the cleanup record, quarantine the adapter, and keep process-wide admission
//! withheld (or release admission when the panic happened before lease
//! ownership), rather than treating the panic as ordinary telemetry failure.

use std::{
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

use cap_std::{ambient_authority, fs::Dir};
use metrics::{
    Counter,
    CounterFn,
    Gauge,
    Histogram,
    HistogramFn,
    Key,
    KeyName,
    Metadata,
    Recorder,
    SharedString,
    Unit,
};
use tempfile::TempDir;

use super::{
    cancel_support::{gated_adapter, measure_on, owned_request, short_config},
    fake::{FakeRunner, Mode},
    metrics::run_isolated_children,
    support::FakeProcessTable,
};
use crate::{
    agent_browser::{
        AgentBrowserAdapter,
        CaseRun,
        Support,
        admission::{Admission, SharedAdmission},
        fs::{DirectoryOps, SystemDirectoryOps},
        ownership::ProcessTable,
        process::ProcessRunner,
        trace::SystemClock,
    },
    case::{CancellationToken, MeasurementOutcome},
};

/// The quarantine counter whose increment simulates a panicking telemetry
/// callback after cleanup fails verification.
const QUARANTINE_COUNTER: &str = "gallus.browser.quarantine";
const CLEANUP_HISTOGRAM: &str = "gallus.browser.cleanup.duration_ms";

/// A recorder that panics once when the selected counter is incremented.
struct PanicOnceRecorder {
    panicked: Arc<AtomicBool>,
    target: &'static str,
}

impl Recorder for PanicOnceRecorder {
    fn describe_counter(&self, _key: KeyName, _unit: Option<Unit>, _description: SharedString) {}

    fn describe_gauge(&self, _key: KeyName, _unit: Option<Unit>, _description: SharedString) {}

    fn describe_histogram(&self, _key: KeyName, _unit: Option<Unit>, _description: SharedString) {}

    fn register_counter(&self, key: &Key, _metadata: &Metadata<'_>) -> Counter {
        if key.name() == self.target {
            return Counter::from_arc(Arc::new(PanicOnceCounter {
                panicked: Arc::clone(&self.panicked),
            }));
        }
        Counter::noop()
    }

    fn register_gauge(&self, _key: &Key, _metadata: &Metadata<'_>) -> Gauge { Gauge::noop() }

    fn register_histogram(&self, key: &Key, _metadata: &Metadata<'_>) -> Histogram {
        if key.name() == self.target {
            Histogram::from_arc(Arc::new(PanicOnceHistogram(Arc::clone(&self.panicked))))
        } else {
            Histogram::noop()
        }
    }
}

struct PanicOnceHistogram(Arc<AtomicBool>);

impl HistogramFn for PanicOnceHistogram {
    fn record(&self, _value: f64) { panic_once(&self.0, "injected cleanup histogram panic"); }
}

/// Panics on the first call and becomes inert after, for one-shot injections.
fn panic_once(panicked: &AtomicBool, message: &str) {
    assert!(panicked.swap(true, Ordering::SeqCst), "{message}");
}

/// A counter handler that panics on its first increment and is inert after.
struct PanicOnceCounter {
    panicked: Arc<AtomicBool>,
}

impl CounterFn for PanicOnceCounter {
    fn increment(&self, _value: u64) {
        panic_once(&self.panicked, "injected quarantine telemetry panic");
    }

    fn absolute(&self, _value: u64) {}
}

/// A directory seam whose first removal panics during lease rollback.
struct PanickingDirectoryOps {
    panicked: Arc<AtomicBool>,
}

impl DirectoryOps for PanickingDirectoryOps {
    fn remove(&self, _root: &Path, _name: &str) -> Result<(), String> {
        panic_once(&self.panicked, "injected lease rollback panic");
        Ok(())
    }
}

/// Builds an adapter with an injected process table and admission.
fn panic_adapter(
    admission: Arc<dyn Admission>,
    table: Arc<FakeProcessTable>,
    directories: Arc<dyn DirectoryOps>,
    config: crate::agent_browser::AgentBrowserConfig,
) -> AgentBrowserAdapter {
    let runner: Arc<dyn ProcessRunner> = FakeRunner::new(Mode::WellFormed(super::well_formed()));
    AgentBrowserAdapter::with_support(
        config,
        Support {
            runner,
            processes: table as Arc<dyn ProcessTable>,
            directories,
            clock: Arc::new(SystemClock),
            admission,
        },
    )
}

/// Asserts the injected panic preserved the owned cleanup record.
fn assert_preserved_cleanup(panicked: &AtomicBool, run: &CaseRun, outcome: &MeasurementOutcome) {
    assert!(
        panicked.load(Ordering::SeqCst),
        "the injected quarantine telemetry panic must have fired once"
    );
    assert!(run.is_finished(), "a panicked case must still finish");
    assert!(
        run.has_unverified_cleanup(),
        "the unverified cleanup record must survive a telemetry panic"
    );
    assert!(
        outcome.cleanup.is_some(),
        "the cleanup failure record must be preserved: {outcome:?}"
    );
    assert!(
        outcome
            .cleanup
            .as_ref()
            .is_some_and(|failure| failure.to_string().contains("survived close")),
        "the original survivor cleanup failure must be preserved: {outcome:?}"
    );
    assert!(
        outcome.failure.is_none(),
        "the telemetry panic must not replace the measured result with a transport failure: \
         {outcome:?}"
    );
}

/// Asserts admission stays withheld and the owning adapter stays quarantined.
fn assert_withheld_admission(
    admission: &Arc<SharedAdmission>,
    adapter: &AgentBrowserAdapter,
    root: &TempDir,
) {
    assert!(
        admission.try_acquire().is_none(),
        "process-wide admission must remain withheld after the telemetry panic"
    );
    let contender = gated_adapter(
        FakeRunner::new(Mode::WellFormed(super::well_formed())) as Arc<dyn ProcessRunner>,
        Arc::clone(admission) as Arc<dyn Admission>,
        short_config(root),
    );
    let busy = measure_on(&contender);
    assert_eq!(
        busy.reason().name(),
        "busy",
        "a contender must observe withheld admission: {busy:?}"
    );
    let quarantined = measure_on(adapter);
    assert_eq!(
        quarantined.reason().name(),
        "quarantined",
        "the owning adapter must remain quarantined: {quarantined:?}"
    );
}

/// Runs the one-shot panic scenario in an isolated child process.
fn one_shot_telemetry_panic_scenario() {
    let panicked = Arc::new(AtomicBool::new(false));
    metrics::set_global_recorder(PanicOnceRecorder {
        panicked: Arc::clone(&panicked),
        target: QUARANTINE_COUNTER,
    })
    .expect("no other test installs a global metrics recorder");

    let root = TempDir::new().expect("the scratch root should exist");
    let admission = Arc::new(SharedAdmission::default());
    let table = Arc::new(FakeProcessTable::new(vec![
        Ok(FakeProcessTable::owned(vec![42])),
        Ok(FakeProcessTable::owned(vec![42])),
    ]));
    let adapter = panic_adapter(
        Arc::clone(&admission) as Arc<dyn Admission>,
        table,
        Arc::new(SystemDirectoryOps),
        short_config(&root),
    );
    let run = CaseRun::start(adapter.clone(), owned_request(), CancellationToken::new());
    let outcome = run.wait_completed();

    assert_preserved_cleanup(&panicked, &run, &outcome);
    assert_withheld_admission(&admission, &adapter, &root);
}

/// A panic during lease rollback, before lease ownership is published, must
/// release admission because no browser process tree was acquired.
#[test]
fn a_pre_lease_panic_releases_admission_without_an_unverified_cleanup_record() {
    let root = TempDir::new().expect("the scratch root should exist");
    let blocked = root.path().join("blocked-browser-root");
    let ambient = Dir::open_ambient_dir(root.path(), ambient_authority())
        .expect("the temporary root should open");
    ambient
        .write("blocked-browser-root", b"not a directory")
        .expect("the blocking file should be created");

    let admission = Arc::new(SharedAdmission::default());
    let panicked = Arc::new(AtomicBool::new(false));
    let mut config = short_config(&root);
    config.browser_root = blocked;
    let adapter = panic_adapter(
        Arc::clone(&admission) as Arc<dyn Admission>,
        Arc::new(FakeProcessTable::new(Vec::new())),
        Arc::new(PanickingDirectoryOps {
            panicked: Arc::clone(&panicked),
        }),
        config,
    );
    let run = CaseRun::start(adapter.clone(), owned_request(), CancellationToken::new());
    let outcome = run.wait_completed();

    assert_pre_lease_panic_state(&panicked, &run, &outcome);
    assert_pre_lease_admission_released(&admission, &adapter, &root);
}

/// Asserts a pre-lease rollback panic records no cleanup and surfaces its error.
fn assert_pre_lease_panic_state(
    panicked: &AtomicBool,
    run: &CaseRun,
    outcome: &MeasurementOutcome,
) {
    assert!(
        panicked.load(Ordering::SeqCst),
        "the injected lease rollback panic must have fired"
    );
    assert!(
        !run.has_unverified_cleanup(),
        "a pre-lease rollback panic owns no cleanup to verify: {outcome:?}"
    );
    assert!(
        outcome.cleanup.is_none(),
        "a pre-lease rollback panic must not record a cleanup failure: {outcome:?}"
    );
    assert!(
        outcome
            .failure
            .as_ref()
            .is_some_and(|failure| failure.to_string().contains("internal panic")
                && !failure.to_string().contains("lease rollback panic")),
        "the transport failure must categorize the panic without exposing its payload: {outcome:?}"
    );
}

/// Asserts pre-lease panic releases admission, quarantines its slot and leaves
/// a healthy adapter able to run.
fn assert_pre_lease_admission_released(
    admission: &Arc<SharedAdmission>,
    adapter: &AgentBrowserAdapter,
    root: &TempDir,
) {
    assert!(
        admission.try_acquire().is_some(),
        "admission must be released after a panic before lease ownership"
    );
    let poisoned = measure_on(adapter);
    assert_eq!(
        poisoned.reason().name(),
        "quarantined",
        "a panic while the slot guard is held must fail closed: {poisoned:?}"
    );
    assert!(
        poisoned
            .reason()
            .detail()
            .is_some_and(|detail| detail.contains("lock is poisoned")),
        "the owning slot must report the poisoned lock rather than a cleanup failure: {poisoned:?}"
    );
    let healthy = gated_adapter(
        FakeRunner::new(Mode::WellFormed(super::well_formed())) as Arc<dyn ProcessRunner>,
        Arc::clone(admission) as Arc<dyn Admission>,
        short_config(root),
    );
    assert_eq!(
        measure_on(&healthy).reason().name(),
        "passed",
        "a pre-lease panic must release process-wide admission for a healthy adapter"
    );
}

/// Runs the telemetry panic scenario in a fresh process so its global
/// recorder and admission state are isolated from other tests.
#[test]
fn a_telemetry_panic_after_unverified_cleanup_preserves_ownership() {
    run_isolated_children(&[
        "agent_browser::width_driver::panic_telemetry::one_shot_telemetry_panic_isolated_child",
    ]);
}

/// The ignored child scenario for the isolated telemetry panic regression.
#[test]
#[ignore = "isolated child scenario for \
            a_telemetry_panic_after_unverified_cleanup_preserves_ownership"]
fn one_shot_telemetry_panic_isolated_child() { one_shot_telemetry_panic_scenario(); }

/// A completed clean scan remains verified even if its completion metric panics.
#[test]
fn a_cleanup_histogram_panic_preserves_verified_admission() {
    run_isolated_children(&[
        "agent_browser::width_driver::panic_telemetry::cleanup_histogram_panic_isolated_child",
    ]);
}

#[test]
#[ignore = "isolated child for cleanup histogram panic"]
fn cleanup_histogram_panic_isolated_child() {
    let panicked = Arc::new(AtomicBool::new(false));
    metrics::set_global_recorder(PanicOnceRecorder {
        panicked: Arc::clone(&panicked),
        target: CLEANUP_HISTOGRAM,
    })
    .expect("the child must install its isolated recorder");
    let root = TempDir::new().expect("the scratch root should exist");
    let admission = Arc::new(SharedAdmission::default());
    let adapter = panic_adapter(
        Arc::clone(&admission) as Arc<dyn Admission>,
        Arc::new(FakeProcessTable::new(Vec::new())),
        Arc::new(SystemDirectoryOps),
        short_config(&root),
    );
    let run = CaseRun::start(adapter, owned_request(), CancellationToken::new());
    let outcome = run.wait_completed();
    assert!(
        panicked.load(Ordering::SeqCst),
        "the cleanup metric must panic once"
    );
    assert!(
        !run.has_unverified_cleanup(),
        "the clean scan must stay verified: {outcome:?}"
    );
    assert!(
        outcome.cleanup.is_none(),
        "the completed cleanup report must survive telemetry: {outcome:?}"
    );
    assert!(
        admission.try_acquire().is_some(),
        "verified cleanup must release admission"
    );
}
