//! Regression for a tracing subscriber panic while entering the inherited span.
//!
//! The supervisor thread enters the caller's active span before publishing its
//! outcome. A subscriber that panics during `Span::enter` must still produce a
//! terminal `CaseRun` outcome so callers and pool close never wait forever.
//! The scenario installs a process-wide subscriber and runs in an isolated
//! child test process.

use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    time::Duration,
};

use tempfile::TempDir;
use tracing::{
    Event,
    Metadata,
    Subscriber,
    span::{Attributes, Id, Record},
    subscriber::set_global_default,
};

use super::{
    cancel_support::{gated_adapter, owned_request, short_config},
    fake::{FakeRunner, Mode},
    metrics::run_isolated_children,
};
use crate::{
    agent_browser::{
        admission::{Admission, SharedAdmission},
        process::ProcessRunner,
    },
    case::{CancellationToken, MeasurementFailure, MeasurementOutcome},
};

/// A subscriber that panics once when the armed caller span is entered.
struct PanicOnEnterSubscriber {
    panicked: Arc<AtomicBool>,
    armed: Arc<AtomicBool>,
    next_span: AtomicU64,
}

impl Subscriber for PanicOnEnterSubscriber {
    fn enabled(&self, _metadata: &Metadata<'_>) -> bool { true }

    fn new_span(&self, _span: &Attributes<'_>) -> Id {
        Id::from_u64(self.next_span.fetch_add(1, Ordering::Relaxed))
    }

    fn record(&self, _span: &Id, _values: &Record<'_>) {}

    fn record_follows_from(&self, _span: &Id, _follows: &Id) {}

    fn event(&self, _event: &Event<'_>) {}

    fn enter(&self, _span: &Id) {
        assert!(
            !self.armed.load(Ordering::SeqCst) || self.panicked.swap(true, Ordering::SeqCst),
            "injected span-entry panic"
        );
    }

    fn exit(&self, _span: &Id) {}
}

/// Runs the span-entry panic scenario in an isolated child process.
fn span_entry_panic_scenario() {
    let panicked = Arc::new(AtomicBool::new(false));
    let armed = Arc::new(AtomicBool::new(false));
    set_global_default(PanicOnEnterSubscriber {
        panicked: Arc::clone(&panicked),
        armed: Arc::clone(&armed),
        next_span: AtomicU64::new(1),
    })
    .expect("the isolated child should install its tracing subscriber");

    // Enter the caller span before arming the subscriber; the supervisor's
    // inherited entry is the one-shot panic target.
    let caller = tracing::info_span!("active_caller_span");
    let _caller_guard = caller.enter();
    let root = TempDir::new().expect("the scratch root should exist");
    let admission = Arc::new(SharedAdmission::default());
    let adapter = gated_adapter(
        FakeRunner::new(Mode::WellFormed(super::well_formed())) as Arc<dyn ProcessRunner>,
        Arc::clone(&admission) as Arc<dyn Admission>,
        short_config(&root),
    );
    armed.store(true, Ordering::SeqCst);
    let started = adapter.now();
    let run = crate::agent_browser::CaseRun::start_at(
        adapter,
        owned_request(),
        CancellationToken::new(),
        started,
    );

    let waited = run.wait_until(Duration::from_secs(2));
    assert!(
        waited.expired_after().is_none(),
        "a span-entry panic must complete the run instead of blocking waiters: {waited:?}"
    );
    assert!(
        panicked.load(Ordering::SeqCst),
        "the one-shot subscriber panic on span entry must have fired"
    );
    assert!(
        run.is_finished(),
        "the panicked run must publish its outcome"
    );
    let outcome = waited.into_outcome();
    assert_span_entry_failure(&outcome);
    assert!(
        admission.try_acquire().is_some(),
        "a span-entry panic before lease acquisition must release admission"
    );
}

/// Asserts the span-entry panic became the terminal transport failure without
/// inventing a cleanup record.
fn assert_span_entry_failure(outcome: &MeasurementOutcome) {
    assert!(
        outcome.cleanup.is_none(),
        "a panic before lease acquisition owns no cleanup record: {outcome:?}"
    );
    assert!(
        outcome.failure.as_ref().is_some_and(|failure| matches!(
            failure,
            MeasurementFailure::Transport(message) if message.contains("case supervisor panicked")
        )),
        "the span-entry panic must be reported as the terminal failure: {outcome:?}"
    );
}

/// Runs the span-entry panic scenario in a fresh process so its global
/// subscriber is isolated from other tests.
#[test]
fn a_span_entry_panic_still_completes_the_case_run() {
    run_isolated_children(&[
        "agent_browser::width_driver::span_panic::span_entry_panic_isolated_child",
    ]);
}

/// The ignored child scenario for the span-entry panic regression.
#[test]
#[ignore = "isolated child scenario for a_span_entry_panic_still_completes_the_case_run"]
fn span_entry_panic_isolated_child() { span_entry_panic_scenario(); }
