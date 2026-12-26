//! Regressions for tracing subscriber panics at supervisor boundaries.
//!
//! The supervisor thread enters the caller's active span before publishing its
//! outcome. A subscriber that panics during `Span::enter` must still produce a
//! terminal `CaseRun` outcome so callers and pool close never wait forever.
//! A subscriber that panics on the batch start event must also leave the direct
//! child terminated and reaped rather than unwinding past its ownership. Both
//! scenarios install a process-wide subscriber and run in isolated child test
//! processes.

use std::{
    ffi::OsString,
    panic::{AssertUnwindSafe, catch_unwind},
    path::{Path, PathBuf},
    sync::{
        Arc,
        Mutex,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    thread::{self, ThreadId},
    time::Duration,
};

use cap_std::{ambient_authority, fs::Dir};
use tempfile::TempDir;
use tracing::{
    Event,
    Metadata,
    Subscriber,
    field::{Field, Visit},
    span::{Attributes, Id, Record},
    subscriber::set_global_default,
};
use tracing_core::span::Current;

use super::{
    cancel_support::{gated_adapter, owned_request, short_config},
    fake::{FakeRunner, Mode},
    live::{is_alive, recorded, settles_within},
    metrics::run_isolated_children,
};
use crate::{
    agent_browser::{
        AgentBrowserAdapter,
        WaitOutcome,
        admission::{Admission, SharedAdmission},
        process::{Deadline, ProcessRunner, ProcessSpec, StartedEvent, SystemRunner},
        termination,
    },
    case::{CancellationToken, MeasurementFailure, MeasurementOutcome},
};

/// A tracing subscriber that panics once when the armed caller span is entered.
struct PanicOnEnterSubscriber {
    panicked: Arc<AtomicBool>,
    armed: Arc<AtomicU64>,
    triggered: Arc<AtomicU64>,
    next_span: AtomicU64,
    spans: Mutex<Vec<(u64, &'static Metadata<'static>)>>,
    current: Mutex<Vec<(ThreadId, Id)>>,
}

impl PanicOnEnterSubscriber {
    fn metadata_for(&self, id: u64) -> Option<&'static Metadata<'static>> {
        self.spans.lock().ok().and_then(|spans| {
            spans
                .iter()
                .find(|(span, _)| *span == id)
                .map(|(_, meta)| *meta)
        })
    }
}

impl Subscriber for PanicOnEnterSubscriber {
    fn enabled(&self, _metadata: &Metadata<'_>) -> bool { true }

    fn new_span(&self, attributes: &Attributes<'_>) -> Id {
        let id = self.next_span.fetch_add(1, Ordering::Relaxed);
        if let Ok(mut spans) = self.spans.lock() {
            spans.push((id, attributes.metadata()));
        }
        Id::from_u64(id)
    }

    fn record(&self, _span: &Id, _values: &Record<'_>) {}

    fn record_follows_from(&self, _span: &Id, _follows: &Id) {}

    fn event(&self, _event: &Event<'_>) {}

    fn enter(&self, span: &Id) {
        let id = span.into_u64();
        if self.armed.load(Ordering::SeqCst) == id && !self.panicked.swap(true, Ordering::SeqCst) {
            self.triggered.store(id, Ordering::SeqCst);
            panic!("injected span-entry panic");
        }
        if let Ok(mut current) = self.current.lock() {
            current.push((thread::current().id(), span.clone()));
        }
    }

    fn exit(&self, span: &Id) {
        if let Ok(mut current) = self.current.lock() {
            let thread = thread::current().id();
            if let Some(index) = current
                .iter()
                .rposition(|(owner, entered)| *owner == thread && entered == span)
            {
                current.remove(index);
            }
        }
    }

    fn current_span(&self) -> Current {
        let thread = thread::current().id();
        let current = self.current.lock().ok().and_then(|current| {
            current
                .iter()
                .rfind(|(owner, _)| *owner == thread)
                .map(|(_, span)| span.clone())
        });
        current
            .and_then(|span| {
                self.metadata_for(span.into_u64())
                    .map(|metadata| Current::new(span, metadata))
            })
            .unwrap_or_else(Current::none)
    }
}

/// Handles shared with the one-shot span-entry subscriber.
struct SubscriberHandles {
    panicked: Arc<AtomicBool>,
    armed: Arc<AtomicU64>,
    triggered: Arc<AtomicU64>,
}

/// Installs the one-shot span-entry subscriber in the isolated child process.
fn install_subscriber() -> SubscriberHandles {
    let handles = SubscriberHandles {
        panicked: Arc::new(AtomicBool::new(false)),
        armed: Arc::new(AtomicU64::new(0)),
        triggered: Arc::new(AtomicU64::new(0)),
    };
    set_global_default(PanicOnEnterSubscriber {
        panicked: Arc::clone(&handles.panicked),
        armed: Arc::clone(&handles.armed),
        triggered: Arc::clone(&handles.triggered),
        next_span: AtomicU64::new(1),
        spans: Mutex::new(Vec::new()),
        current: Mutex::new(Vec::new()),
    })
    .expect("the isolated child should install its tracing subscriber");
    handles
}

/// Builds the gated adapter with its own roots and shared admission.
fn build_gated_adapter(root: &TempDir) -> (AgentBrowserAdapter, Arc<SharedAdmission>) {
    let admission = Arc::new(SharedAdmission::default());
    let adapter = gated_adapter(
        FakeRunner::new(Mode::WellFormed(super::well_formed())) as Arc<dyn ProcessRunner>,
        Arc::clone(&admission) as Arc<dyn Admission>,
        short_config(root),
    );
    (adapter, admission)
}

/// Runs the span-entry panic scenario in an isolated child process.
fn span_entry_panic_scenario() {
    let handles = install_subscriber();
    // Enter the caller span before arming the subscriber; the supervisor's
    // inherited entry is the one-shot panic target.
    let caller = tracing::info_span!("active_caller_span");
    let _caller_guard = caller.enter();
    let caller_id = caller
        .id()
        .expect("the caller span must be enabled before starting the run");
    assert_eq!(
        tracing::Span::current().id(),
        Some(caller_id.clone()),
        "the subscriber must report the entered caller span as current"
    );
    let root = TempDir::new().expect("the scratch root should exist");
    let (adapter, admission) = build_gated_adapter(&root);
    let caller_id_value = caller_id.into_u64();
    handles.armed.store(caller_id_value, Ordering::SeqCst);
    let started = adapter.now();
    let run = crate::agent_browser::CaseRun::start_at(
        adapter,
        owned_request(),
        CancellationToken::new(),
        started,
    );

    let waited = run.wait_until(Duration::from_secs(2));
    assert_span_entry_completed(&handles, caller_id_value, &waited);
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

/// Asserts the span-entry panic fired on the inherited caller span and the
/// waiter completed instead of blocking.
fn assert_span_entry_completed(
    handles: &SubscriberHandles,
    caller_id_value: u64,
    waited: &WaitOutcome,
) {
    assert!(
        waited.expired_after().is_none(),
        "a span-entry panic must complete the run instead of blocking waiters: {waited:?}"
    );
    assert!(
        handles.panicked.load(Ordering::SeqCst),
        "the one-shot subscriber panic on span entry must have fired"
    );
    assert_eq!(
        handles.triggered.load(Ordering::SeqCst),
        caller_id_value,
        "the one-shot panic must fire on the inherited caller span entry"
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

/// A tracing subscriber that panics once on the batch start event.
struct PanicOnStartSubscriber {
    panicked: Arc<AtomicBool>,
}

impl Subscriber for PanicOnStartSubscriber {
    fn enabled(&self, _metadata: &Metadata<'_>) -> bool { true }

    fn new_span(&self, _span: &Attributes<'_>) -> Id { Id::from_u64(1) }

    fn record(&self, _span: &Id, _values: &Record<'_>) {}

    fn record_follows_from(&self, _span: &Id, _follows: &Id) {}

    fn event(&self, event: &Event<'_>) {
        let mut visitor = StartMessageVisitor::default();
        event.record(&mut visitor);
        if visitor.message.contains("browser batch started")
            && !self.panicked.swap(true, Ordering::SeqCst)
        {
            panic!("injected start-event panic");
        }
    }

    fn enter(&self, _span: &Id) {}

    fn exit(&self, _span: &Id) {}
}

/// Captures the formatted event message for the start-event subscriber.
#[derive(Default)]
struct StartMessageVisitor {
    message: String,
}

impl Visit for StartMessageVisitor {
    fn record_debug(&mut self, field: &Field, value: &dyn std::fmt::Debug) {
        if field.name() == "message" {
            self.message = format!("{value:?}");
        }
    }
}

/// Escapes a path for interpolation into a `/bin/sh` script.
fn shell_path(path: &Path) -> String { path.to_string_lossy().replace('\'', "'\\''") }

/// Reports whether `/proc/<pid>` exists, so a zombie differs from a reaped
/// child.
fn proc_entry_exists(pid: u32) -> bool {
    Dir::open_ambient_dir(format!("/proc/{pid}"), ambient_authority()).is_ok()
}

/// Runs the start-event panic scenario in an isolated child process.
fn start_event_panic_scenario() {
    let panicked = Arc::new(AtomicBool::new(false));
    set_global_default(PanicOnStartSubscriber {
        panicked: Arc::clone(&panicked),
    })
    .expect("the isolated child should install its tracing subscriber");
    let root = TempDir::new().expect("the scratch root should exist");
    let handoff = root.path().join("handoff");
    Dir::create_ambient_dir_all(&handoff, ambient_authority())
        .expect("the handoff directory should be creatable");
    let pid_path = handoff.join("child.pid");
    let script = format!(
        "printf '%s' \"$$\" > '{}'; cat >/dev/null; exec sleep 30",
        shell_path(&pid_path)
    );
    let spec = ProcessSpec {
        program: PathBuf::from("/bin/sh"),
        arguments: vec![OsString::from("-c"), OsString::from(script)],
        environment: vec![(OsString::from("PATH"), OsString::from("/usr/bin:/bin"))],
        working_directory: Some(handoff),
        // The child records its pid, then drains this pipe before sleeping, so
        // handoff completes only after the pid is observable and the child is
        // still alive when the start event panics.
        stdin: vec![b'x'; 128 * 1024],
        deadline: Deadline::after(Duration::from_secs(10)),
        cancellation: None,
        started_event: Some(StartedEvent {
            adapter_id: 7,
            generation: 3,
            stage: "readiness",
        }),
    };
    let Err(payload) = catch_unwind(AssertUnwindSafe(|| {
        SystemRunner::default().run_observed(&spec)
    })) else {
        panic!("the start-event panic must propagate out of the runner");
    };
    let message = payload
        .downcast_ref::<&str>()
        .map(|text| (*text).to_owned())
        .or_else(|| payload.downcast_ref::<String>().cloned())
        .unwrap_or_default();
    assert!(
        panicked.load(Ordering::SeqCst),
        "the one-shot start-event subscriber panic must have fired"
    );
    assert!(
        message.contains("injected start-event panic"),
        "the caught panic must be the injected start-event panic: {message}"
    );
    let pid = recorded(root.path(), "child.pid")
        .expect("the child must publish its pid before handoff completes");
    assert!(
        !is_alive(pid).expect("the child liveness must be inspectable"),
        "the start-event panic must terminate the direct child: pid {pid}"
    );
    let settled = settles_within(Duration::from_secs(3), || {
        Ok(!termination::process_group_exists(pid) && !proc_entry_exists(pid))
    })
    .expect("the process liveness must be inspectable");
    assert!(
        settled,
        "the start-event panic must reap the direct child and leave no group member: pgid {pid}"
    );
    assert!(
        !proc_entry_exists(pid),
        "the direct child must be reaped rather than left as a zombie: pid {pid}"
    );
}

/// Runs the start-event panic scenario in a fresh process so its global
/// subscriber is isolated from other tests.
#[test]
fn a_start_event_panic_terminates_and_reaps_the_child() {
    run_isolated_children(&[
        "agent_browser::width_driver::span_panic::start_event_panic_isolated_child",
    ]);
}

/// The ignored child scenario for the start-event panic regression.
#[test]
#[ignore = "isolated child scenario for a_start_event_panic_terminates_and_reaps_the_child"]
fn start_event_panic_isolated_child() { start_event_panic_scenario(); }
