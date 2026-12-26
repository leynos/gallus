//! Shared fixtures for isolated one-shot panic regressions of the Python pool.
//!
//! Each scenario installs a process-wide tracing subscriber, so the tests that
//! use these fixtures run in fresh child test processes. The stand-in CLI
//! leaves a labelled stranger that cleanup cannot verify as owned; the guard
//! retains a verified pidfd for that stranger and signals the handle when the
//! scenario ends.

use std::{
    path::{Path, PathBuf},
    sync::{
        Arc,
        Mutex,
        atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering},
        mpsc,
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
        OwnedCaseRequest,
        Scenario as CoreScenario,
        Selector,
        Url,
        Viewport as CoreViewport,
    },
    contract::Contract as CoreContract,
};
use tempfile::TempDir;
use tracing::{
    Event,
    Metadata,
    Subscriber,
    field::{Field, Visit},
    span::{Attributes, Id, Record},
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
/// exits immediately unless a close gate is requested, so cleanup reaches that
/// survivor scan promptly.
const STAND_IN: &str = r#"#!/usr/bin/env python3
import os, subprocess, sys, time

HANDOFF = "@HANDOFF@"
args = sys.argv[1:]
if "close" in args:
    if os.path.exists(os.path.join(HANDOFF, "gate-close")):
        with open(os.path.join(HANDOFF, "close-waiting"), "w") as marker:
            marker.write("waiting\n")
        while not os.path.exists(os.path.join(HANDOFF, "release-close")):
            time.sleep(0.01)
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
            pid = open(pidfile).read().strip()
            stat_path = f"/proc/{pid}/stat"
            if pid and os.path.exists(stat_path):
                stat = open(stat_path).read()
                start = stat.rsplit(")", 1)[1].split()[19]
                with open(os.path.join(HANDOFF, "stranger.handle"), "w") as handle:
                    handle.write(f"{pid} {start}\n")
                break
        time.sleep(0.01)
sys.stdin.read()
sys.exit(1)
"#;

/// A scratch environment that delegates real filesystem operations while
/// counting root removals.
pub(crate) struct TrackingEnvironment {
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

    /// Returns how many times scratch-root removal was requested.
    pub(crate) fn remove_calls(&self) -> usize { self.removed.load(Ordering::Relaxed) }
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

/// A tracing subscriber that panics once on a matching event.
///
/// An optional handoff directory lets the subscriber release a gated stand-in
/// close when it observes the wait-for-runs debug event, allowing a test to
/// reach the unverified-cleanup warning deterministically.
pub(crate) struct PanicOnceSubscriber {
    panicked: Arc<AtomicBool>,
    target: &'static str,
    release: Option<PathBuf>,
    wait_signal: Mutex<Option<mpsc::Sender<()>>>,
    panic_signal: Mutex<Option<mpsc::Sender<()>>>,
    next_span: AtomicU64,
}

impl PanicOnceSubscriber {
    /// Builds a subscriber that panics once on an event containing `target`.
    pub(crate) fn new(
        panicked: Arc<AtomicBool>,
        target: &'static str,
        release: Option<PathBuf>,
    ) -> Self {
        Self {
            panicked,
            target,
            release,
            wait_signal: Mutex::new(None),
            panic_signal: Mutex::new(None),
            next_span: AtomicU64::new(1),
        }
    }

    /// Signals once when a wait-for-runs event is observed after the one-shot
    /// panic has already fired, so a test can release gated cleanup only after
    /// the retry reaches its pending wait.
    pub(crate) fn with_wait_signal(self, sender: mpsc::Sender<()>) -> Self {
        if let Ok(mut slot) = self.wait_signal.lock() {
            *slot = Some(sender);
        }
        self
    }

    /// Signals once when the injected panic fires, so a test can wait for the
    /// panic checkpoint before asserting its flag or the blocked drop.
    pub(crate) fn with_panic_signal(self, sender: mpsc::Sender<()>) -> Self {
        if let Ok(mut slot) = self.panic_signal.lock() {
            *slot = Some(sender);
        }
        self
    }

    fn signal_panic(&self) {
        let sender = self
            .panic_signal
            .lock()
            .ok()
            .and_then(|mut slot| slot.take());
        if let Some(sender) = sender {
            let _ = sender.send(()).ok();
        }
    }

    fn signal_retry_wait(&self, is_wait_event: bool) {
        if !is_wait_event || !self.panicked.load(Ordering::SeqCst) {
            return;
        }
        let sender = self
            .wait_signal
            .lock()
            .ok()
            .and_then(|mut slot| slot.take());
        if let Some(sender) = sender {
            let _ = sender.send(()).ok();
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
        let is_wait_event = visitor
            .message
            .contains("waiting for outstanding browser cases");
        if let Some(handoff) = &self.release
            && is_wait_event
        {
            write_release_close(handoff);
        }
        self.signal_retry_wait(is_wait_event);
        if visitor.message.contains(self.target) && !self.panicked.swap(true, Ordering::SeqCst) {
            self.signal_panic();
            panic!("injected telemetry panic");
        }
    }

    fn enter(&self, _span: &Id) {}

    fn exit(&self, _span: &Id) {}
}

/// Captures the formatted event message for subscriber checks.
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

/// Writes the release marker that lets a gated stand-in close finish.
pub(crate) fn write_release_close(handoff: &Path) {
    if let Ok(directory) = Dir::open_ambient_dir(handoff, ambient_authority()) {
        let _ = directory.write("release-close", b"");
    }
}

/// Escapes a path for embedding in the stand-in's Python string literal.
fn path_text(path: &Path) -> String {
    path.to_str()
        .expect("the temporary handoff path should be UTF-8")
        .replace('\\', "\\\\")
        .replace('"', "\\\"")
}

/// Writes the stand-in CLI and returns its executable path and handoff root.
fn write_stand_in(root: &Path, gate_close: bool) -> (PathBuf, PathBuf) {
    let handoff = root.join("handoff");
    Dir::create_ambient_dir_all(&handoff, ambient_authority())
        .expect("the handoff directory should be creatable");
    if gate_close {
        let handoff_dir = Dir::open_ambient_dir(&handoff, ambient_authority())
            .expect("the handoff directory should open");
        handoff_dir
            .write("gate-close", b"")
            .expect("the close gate should be writable");
    }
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
pub(crate) fn panic_pool(
    root: &TempDir,
    gate_close: bool,
) -> (BrowserViewPool, Arc<TrackingEnvironment>, PathBuf, PathBuf) {
    let (executable, handoff) = write_stand_in(root.path(), gate_close);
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
pub(crate) fn case_request() -> OwnedCaseRequest {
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
pub(crate) fn contender_adapter(root: &TempDir) -> AgentBrowserAdapter {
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

/// Starts a supervised run and registers it with the pool.
pub(crate) fn registered_run(pool: &BrowserViewPool) -> CaseRun {
    let run = CaseRun::start(
        (*pool.adapter).clone(),
        case_request(),
        CancellationToken::new(),
    );
    lock_state(&pool.state).register(run.clone());
    run
}

/// Runs one isolated child test and reports its captured output on failure.
pub(crate) fn run_isolated_child(test_path: &str) {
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
