//! One-shot panic regression for pool closure ownership.
//!
//! The scenario installs a process-wide tracing subscriber and withholds
//! process-wide admission, so it runs in an isolated child test process. A
//! real stand-in CLI leaves a labelled stranger that cleanup cannot prove
//! owned; the subscriber then panics once on the quarantine telemetry event.
//! Closing the pool must keep admission withheld, report the original
//! unverified cleanup record, and retain the owned scratch root.

use std::{
    path::{Path, PathBuf},
    sync::{
        Arc,
        Mutex,
        atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering},
    },
    time::Duration,
};

use cap_std::{
    ambient_authority,
    fs::{Dir, Permissions, PermissionsExt as _},
};
use gallus_core::{
    agent_browser::{AgentBrowserAdapter, AgentBrowserConfig, CaseRun},
    case::{
        CancellationToken,
        Dpr,
        MeasurementFailure,
        OwnedCaseRequest,
        Scenario as CoreScenario,
        Selector,
        Url,
        Viewport as CoreViewport,
    },
    contract::Contract as CoreContract,
};
use pyo3::Python;
use tempfile::TempDir;
use tracing::{
    Event,
    Metadata,
    Subscriber,
    field::{Field, Visit},
    span::{Attributes, Id, Record},
    subscriber::set_global_default,
};

use super::{BrowserViewPool, lock_state};
use crate::{
    clock::SystemClock,
    pool_state::PoolState,
    scratch::{ScratchEnvironment, ScratchRoot, SystemEnvironment},
};

/// A stand-in agent-browser CLI that leaves a labelled stranger before failing.
///
/// The measurement fails deliberately after spawning the stranger; cleanup
/// still runs and must discover the unverified process. The `close` invocation
/// exits immediately so cleanup reaches that survivor scan promptly.
const STAND_IN: &str = r#"#!/usr/bin/env python3
import os, subprocess, sys, time

HANDOFF = "@HANDOFF@"
args = sys.argv[1:]
if "close" in args:
    sys.exit(0)
namespace = args[args.index("--namespace") + 1] if "--namespace" in args else ""
pidfile = os.path.join(HANDOFF, "stranger.pid")
if not os.path.exists(os.path.join(HANDOFF, "spawned")):
    open(os.path.join(HANDOFF, "spawned"), "w").close()
    subprocess.Popen(
        ["/usr/bin/setsid", "/bin/sh", "-c",
         "trap '' TERM; printf '%s' \"$$\" > \"$1\"; while :; do sleep 1; done",
         "sh", pidfile, namespace],
        env={"PATH": "/usr/bin:/bin"}, stdin=subprocess.DEVNULL,
        stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    for _ in range(500):
        if os.path.exists(pidfile) and os.path.getsize(pidfile) > 0:
            break
        time.sleep(0.01)
sys.stdin.read()
sys.exit(1)
"#;

/// A scratch environment that delegates real filesystem operations while
/// counting root removals.
struct TrackingEnvironment {
    temp_root: PathBuf,
    removed: AtomicUsize,
}

impl TrackingEnvironment {
    fn new(temp_root: PathBuf) -> Self {
        Self {
            temp_root,
            removed: AtomicUsize::new(0),
        }
    }

    fn remove_calls(&self) -> usize { self.removed.load(Ordering::Relaxed) }
}

impl ScratchEnvironment for TrackingEnvironment {
    fn current_dir(&self) -> Result<PathBuf, String> { SystemEnvironment.current_dir() }

    fn temp_dir(&self) -> PathBuf { self.temp_root.clone() }

    fn process_id(&self) -> u32 { SystemEnvironment.process_id() }

    fn claim_root(&self, root: &Path) -> Result<(), String> { SystemEnvironment.claim_root(root) }

    fn create_root(&self, root: &Path) -> Result<(), String> { SystemEnvironment.create_root(root) }

    fn remove_root(&self, root: &Path) -> Result<(), String> {
        self.removed.fetch_add(1, Ordering::Relaxed);
        SystemEnvironment.remove_root(root)
    }
}

/// A tracing subscriber that panics once on the quarantine telemetry event.
struct PanicOnceSubscriber {
    panicked: Arc<AtomicBool>,
    next_span: AtomicU64,
}

impl PanicOnceSubscriber {
    fn new(panicked: Arc<AtomicBool>) -> Self {
        Self {
            panicked,
            next_span: AtomicU64::new(1),
        }
    }
}

impl Subscriber for PanicOnceSubscriber {
    fn enabled(&self, _metadata: &Metadata<'_>) -> bool { true }

    fn new_span(&self, _span: &Attributes<'_>) -> Id {
        Id::from_u64(self.next_span.fetch_add(1, Ordering::Relaxed))
    }

    fn record(&self, _span: &Id, _values: &Record<'_>) {}

    fn record_follows_from(&self, _span: &Id, _follows: &Id) {}

    fn event(&self, event: &Event<'_>) {
        let mut visitor = MessageVisitor::default();
        event.record(&mut visitor);
        if visitor
            .message
            .contains("browser adapter entered quarantine")
            && !self.panicked.swap(true, Ordering::SeqCst)
        {
            panic!("injected quarantine telemetry panic");
        }
    }

    fn enter(&self, _span: &Id) {}

    fn exit(&self, _span: &Id) {}
}

/// Captures the formatted event message for the quarantine-event check.
#[derive(Default)]
struct MessageVisitor {
    message: String,
}

impl Visit for MessageVisitor {
    fn record_debug(&mut self, field: &Field, value: &dyn std::fmt::Debug) {
        if field.name() == "message" {
            self.message = format!("{value:?}");
        }
    }
}

/// Kills the labelled stranger left by the stand-in CLI, even on test failure.
struct StrangerGuard {
    handoff: PathBuf,
}

impl Drop for StrangerGuard {
    fn drop(&mut self) {
        let Ok(directory) = Dir::open_ambient_dir(&self.handoff, ambient_authority()) else {
            return;
        };
        let Ok(bytes) = directory.read("stranger.pid") else {
            return;
        };
        let Ok(text) = String::from_utf8(bytes) else {
            return;
        };
        let Ok(pid) = text.trim().parse::<u32>() else {
            return;
        };
        let _ = std::process::Command::new("/bin/kill")
            .arg("-KILL")
            .arg(pid.to_string())
            .status();
    }
}

/// Escapes a path for embedding in the stand-in's Python string literal.
fn path_text(path: &Path) -> String {
    path.to_str()
        .expect("the temporary handoff path should be UTF-8")
        .replace('\\', "\\\\")
        .replace('"', "\\\"")
}

/// Writes the stand-in CLI and returns its executable path.
fn write_stand_in(root: &Path) -> (PathBuf, PathBuf) {
    let handoff = root.join("handoff");
    Dir::create_ambient_dir_all(&handoff, ambient_authority())
        .expect("the handoff directory should be creatable");
    let script = STAND_IN.replacen("@HANDOFF@", &path_text(&handoff), 1);
    let directory =
        Dir::open_ambient_dir(root, ambient_authority()).expect("the stand-in root should open");
    directory
        .write("stand-in-cli", script)
        .expect("the stand-in CLI should be writable");
    directory
        .set_permissions("stand-in-cli", Permissions::from_mode(0o755))
        .expect("the stand-in CLI should be executable");
    (root.join("stand-in-cli"), handoff)
}

/// Builds a pool whose adapter uses isolated runtime, browser and scratch roots.
fn panic_pool(root: &TempDir) -> (BrowserViewPool, Arc<TrackingEnvironment>, PathBuf, PathBuf) {
    let (executable, handoff) = write_stand_in(root.path());
    let environment = Arc::new(TrackingEnvironment::new(root.path().join("scratch")));
    let scratch =
        ScratchRoot::create(None, environment.as_ref()).expect("the scratch root should create");
    let scratch_path = scratch.path().to_path_buf();
    let mut config = AgentBrowserConfig::new(executable, scratch_path.clone());
    config.runtime_root = root.path().join("runtime");
    config.browser_root = root.path().join("browsers");
    Dir::create_ambient_dir_all(&config.runtime_root, ambient_authority())
        .expect("the runtime root should be creatable");
    config.case_budget = Duration::from_secs(10);
    config.cleanup_budget = Duration::from_secs(3);
    config.readiness_budget = Duration::from_secs(1);
    let pool_environment: Arc<dyn ScratchEnvironment> = environment.clone();
    let pool = BrowserViewPool {
        adapter: Arc::new(AgentBrowserAdapter::new(config)),
        scratch,
        environment: pool_environment,
        clock: Arc::new(SystemClock),
        state: Mutex::new(PoolState::default()),
    };
    (pool, environment, scratch_path, handoff)
}

/// Builds the case request used by both the panicked and contender runs.
fn case_request() -> OwnedCaseRequest {
    let contract = CoreContract::from_galen(
        "@objects\n    checkout css #checkout\n\n= Checkout =\n    checkout:\n        width 240 \
         to 720 px\n",
        "galen-core-v1",
    )
    .expect("the test contract should compile");
    let scenario = CoreScenario::new(
        Url::new("http://127.0.0.1:9/control.html").expect("the URL should be admitted"),
        Selector::new("[data-test-ready]").expect("the selector should be admitted"),
        "panic-pool",
        "width-v1",
    )
    .expect("the scenario should be admitted");
    let viewport = CoreViewport::new(
        1280,
        800,
        Dpr::new(1.0).expect("the DPR should be admitted"),
    )
    .expect("the viewport should be admitted");
    OwnedCaseRequest::new(contract, scenario, viewport)
}

/// Builds an adapter that would fail quickly if admission were wrongly released.
fn contender_adapter(root: &TempDir) -> AgentBrowserAdapter {
    let mut config = AgentBrowserConfig::new(
        PathBuf::from("/bin/false"),
        root.path().join("contender-scratch"),
    );
    config.runtime_root = root.path().join("runtime");
    config.browser_root = root.path().join("browsers");
    config.case_budget = Duration::from_secs(2);
    config.cleanup_budget = Duration::from_secs(1);
    AgentBrowserAdapter::new(config)
}

/// Runs the one-shot panic scenario in an isolated child process.
fn one_shot_panic_scenario() {
    Python::initialize();
    let root = TempDir::new().expect("the temporary root should exist");
    let (mut pool, environment, scratch_path, handoff) = panic_pool(&root);
    let _stranger = StrangerGuard {
        handoff: handoff.clone(),
    };
    let panicked = Arc::new(AtomicBool::new(false));
    set_global_default(PanicOnceSubscriber::new(Arc::clone(&panicked)))
        .expect("the isolated child should install its tracing subscriber");

    let run = CaseRun::start(
        (*pool.adapter).clone(),
        case_request(),
        CancellationToken::new(),
    );
    lock_state(&pool.state).register(run.clone());
    let closed = Python::attach(|py| pool.close(py));
    let outcome = run.wait_completed();

    assert!(
        panicked.load(Ordering::SeqCst),
        "the injected quarantine telemetry panic must have fired once"
    );
    assert!(
        run.has_unverified_cleanup(),
        "the unverified cleanup record must survive the telemetry panic: {outcome:?}"
    );
    assert!(
        outcome
            .cleanup
            .as_ref()
            .is_some_and(|failure| failure.to_string().contains("without verifiable ownership")),
        "the original survivor cleanup failure must be preserved: {outcome:?}"
    );
    let Err(closed) = closed else {
        panic!("closing the pool must report the retained unverified cleanup");
    };
    let message = closed.to_string();
    assert!(
        message.contains("browser cleanup was not verified"),
        "close must report the unverified cleanup: {message}"
    );
    assert!(
        message.contains("without verifiable ownership"),
        "close must preserve the original cleanup failure: {message}"
    );
    assert_eq!(
        environment.remove_calls(),
        0,
        "close must not remove the owned scratch root after an unverified panic"
    );
    assert!(
        scratch_path.exists(),
        "the owned scratch root must be retained on disk: {}",
        scratch_path.display()
    );
    let contender = CaseRun::start(
        contender_adapter(&root),
        case_request(),
        CancellationToken::new(),
    );
    let blocked = contender.wait_completed();
    assert!(
        matches!(blocked.failure, Some(MeasurementFailure::Busy)),
        "process-wide admission must remain withheld after the panic: {blocked:?}"
    );
}

/// Runs the one-shot panic scenario in a fresh process so its global subscriber
/// and withheld admission are isolated from other pool tests.
#[test]
fn a_telemetry_panic_after_unverified_cleanup_preserves_pool_ownership() {
    run_isolated_child("pool::panic_tests::one_shot_panic_isolated_child");
}

/// The ignored child scenario for the isolated pool panic regression.
#[test]
#[ignore = "isolated child scenario for \
            a_telemetry_panic_after_unverified_cleanup_preserves_pool_ownership"]
fn one_shot_panic_isolated_child() { one_shot_panic_scenario(); }

/// Runs one isolated child test and reports its captured output on failure.
fn run_isolated_child(test_path: &str) {
    let executable = std::env::current_exe().expect("the test executable should resolve");
    let output = std::process::Command::new(executable)
        .arg("--ignored")
        .arg("--exact")
        .arg(test_path)
        .arg("--nocapture")
        .output()
        .expect("the isolated panic child should start");
    assert!(
        output.status.success(),
        "isolated scenario {test_path} failed:\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}
