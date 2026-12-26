//! Regressions for a tracing subscriber panic on the batch start event.
//!
//! A subscriber that panics while the batch start event is emitted must not
//! leave the direct child unreaped. The normal regression proves the child is
//! terminated and reaped; the reap-failure regression injects a failed reap
//! wait and proves ownership is retained and handed to the deferred reaper
//! rather than dropping the handle. Both install a process-wide subscriber and
//! run in isolated child test processes.

use std::{
    ffi::OsString,
    panic::{AssertUnwindSafe, catch_unwind},
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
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

use super::{
    live::{is_alive, recorded, settles_within},
    metrics::run_isolated_children,
};
use crate::agent_browser::{
    process::{Deadline, ProcessRunner, ProcessSpec, StartedEvent, SystemRunner},
    termination,
    trace::SystemClock,
};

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

/// Installs the one-shot start-event subscriber and returns its fired flag.
fn install_start_panic_subscriber() -> Arc<AtomicBool> {
    let panicked = Arc::new(AtomicBool::new(false));
    set_global_default(PanicOnStartSubscriber {
        panicked: Arc::clone(&panicked),
    })
    .expect("the isolated child should install its tracing subscriber");
    panicked
}

/// Escapes a path for interpolation into a `/bin/sh` script.
fn shell_path(path: &Path) -> String { path.to_string_lossy().replace('\'', "'\\''") }

/// Reports whether `/proc/<pid>` exists, so a zombie differs from a reaped
/// child.
fn proc_entry_exists(pid: u32) -> bool {
    Dir::open_ambient_dir(format!("/proc/{pid}"), ambient_authority()).is_ok()
}

/// Builds the start-event process specification and its pid file path.
fn prepare_start_event_spec(root: &TempDir) -> (ProcessSpec, PathBuf) {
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
    (spec, pid_path)
}

/// Runs the start-event panic scenario with the supplied runner.
fn run_start_event_panic(runner: &SystemRunner) -> (u32, PathBuf) {
    let root = TempDir::new().expect("the scratch root should exist");
    let (spec, pid_path) = prepare_start_event_spec(&root);
    let Err(payload) = catch_unwind(AssertUnwindSafe(|| runner.run_observed(&spec))) else {
        panic!("the start-event panic must propagate out of the runner");
    };
    let message = payload
        .downcast_ref::<&str>()
        .map(|text| (*text).to_owned())
        .or_else(|| payload.downcast_ref::<String>().cloned())
        .unwrap_or_default();
    assert!(
        message.contains("injected start-event panic"),
        "the caught panic must be the injected start-event panic: {message}"
    );
    let pid = recorded(root.path(), "child.pid")
        .expect("the child must publish its pid before handoff completes");
    (pid, pid_path)
}

/// Asserts the direct child was terminated and reaped with no group member.
fn assert_start_child_reaped(pid: u32) {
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

/// Runs the start-event panic scenario in an isolated child process.
fn start_event_panic_scenario() {
    let panicked = install_start_panic_subscriber();
    let (pid, _pid_path) = run_start_event_panic(&SystemRunner::default());
    assert!(
        panicked.load(Ordering::SeqCst),
        "the one-shot start-event subscriber panic must have fired"
    );
    assert_start_child_reaped(pid);
}

/// A reap wait that always fails, forcing the retained-ownership path.
fn failing_reap_wait(_child: &mut std::process::Child, _grace: Duration) -> Result<bool, String> {
    Err("injected reap wait failure".to_owned())
}

/// Runs the start-event panic scenario with a failed reap wait.
fn start_event_reap_failure_scenario() {
    let panicked = install_start_panic_subscriber();
    let runner = SystemRunner::with_reap_wait(Arc::new(SystemClock), failing_reap_wait);
    let (pid, _pid_path) = run_start_event_panic(&runner);
    assert!(
        panicked.load(Ordering::SeqCst),
        "the one-shot start-event subscriber panic must have fired"
    );
    assert!(
        settles_within(Duration::from_secs(3), || Ok(!proc_entry_exists(pid)))
            .expect("the child reaping must be inspectable"),
        "a failed reap wait must retain ownership and reap the child through the deferred reaper: \
         pid {pid}"
    );
    assert!(
        !proc_entry_exists(pid),
        "the deferred reaper must reap the direct child rather than leave a zombie: pid {pid}"
    );
}

/// Runs the start-event panic scenario in a fresh process so its global
/// subscriber is isolated from other tests.
#[test]
fn a_start_event_panic_terminates_and_reaps_the_child() {
    run_isolated_children(&[
        "agent_browser::width_driver::start_panic::start_event_panic_isolated_child",
    ]);
}

/// The ignored child scenario for the start-event panic regression.
#[test]
#[ignore = "isolated child scenario for a_start_event_panic_terminates_and_reaps_the_child"]
fn start_event_panic_isolated_child() { start_event_panic_scenario(); }

/// A failed reap wait must retain the child and still reap it.
#[test]
fn a_start_event_reap_failure_still_reaps_the_child() {
    run_isolated_children(&[
        "agent_browser::width_driver::start_panic::start_event_reap_failure_isolated_child",
    ]);
}

/// The ignored child scenario for the reap-failure regression.
#[test]
#[ignore = "isolated child scenario for a_start_event_reap_failure_still_reaps_the_child"]
fn start_event_reap_failure_isolated_child() { start_event_reap_failure_scenario(); }
