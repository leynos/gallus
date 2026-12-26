//! Python-boundary budget-expiry regression for `BrowserViewPool::check`.
//!
//! A pool with a short configured budget runs a stand-in CLI that blocks in
//! readiness while an injected clock advances past the whole-case budget. The
//! caller must receive a pending-cleanup result with the leased session
//! evidence, and the pending-expiry warning must be recorded at the Python
//! boundary. The test runs in an isolated child process so its tracing
//! subscriber cannot interfere with other tests.

use std::{
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread::ThreadId,
    time::{Duration, Instant},
};

use cap_std::{
    ambient_authority,
    fs::{Dir, Permissions, PermissionsExt as _},
};
use gallus_core::{
    case::{Dpr, Scenario as CoreScenario, Selector, Url, Viewport as CoreViewport},
    contract::Contract,
};
use pyo3::{Py, Python};
use tempfile::TempDir;
use tracing::{
    Event,
    Metadata,
    Subscriber,
    field::{Field, Visit},
    span::{Attributes, Id, Record},
    subscriber::with_default,
};

use super::{
    BrowserViewPool,
    Contract as PyContract,
    Scenario as PyScenario,
    SuppliedPaths,
    Viewport as PyViewport,
    lock_state,
    panic_support::run_isolated_child,
};
use crate::{CaseResult, clock::Clock, scratch::SystemEnvironment};

/// A stand-in CLI returning valid setup rows and blocking in readiness.
const SCRIPT: &str = r#"#!/usr/bin/env python3
import json, os, sys, time
args = sys.argv[1:]
if "close" in args:
    sys.exit(0)
commands = json.load(sys.stdin)
if commands and commands[0] and commands[0][0] == "wait":
    open("@MARKER@", "w").close()
    time.sleep(30)
    sys.exit(0)
result = []
for command in commands:
    head = command[0] if command else ""
    if head == "open":
        body = {"launched": True}
    elif head == "set":
        body = {"mobile": False, "deviceScaleFactor": 1}
    else:
        body = {}
    result.append({"command": command, "success": True, "result": body, "error": None})
json.dump(result, sys.stdout)
sys.stdout.flush()
"#;

/// A clock that advances past the whole-case budget only on the caller thread
/// once the stand-in reaches readiness. The supervisor keeps the original
/// instant, so it stays in flight while the Python wait deterministically
/// expires into a pending-cleanup result with the leased evidence.
struct ExpiryClock {
    base: Instant,
    budget: Duration,
    marker: PathBuf,
    caller: ThreadId,
}

impl ExpiryClock {
    fn new(budget: Duration, marker: PathBuf) -> Self {
        Self {
            base: Instant::now(),
            budget,
            marker,
            caller: std::thread::current().id(),
        }
    }
}

impl Clock for ExpiryClock {
    fn now(&self) -> Instant {
        if std::thread::current().id() != self.caller || !self.marker.exists() {
            return self.base;
        }
        self.base
            .checked_add(self.budget + Duration::from_secs(1))
            .unwrap_or(self.base)
    }
}

/// A tracing subscriber that records the pending-expiry warning.
struct ExpirySubscriber {
    seen: Arc<AtomicBool>,
}

impl Subscriber for ExpirySubscriber {
    fn enabled(&self, _metadata: &Metadata<'_>) -> bool { true }

    fn new_span(&self, _span: &Attributes<'_>) -> Id { Id::from_u64(1) }

    fn record(&self, _span: &Id, _values: &Record<'_>) {}

    fn record_follows_from(&self, _span: &Id, _follows: &Id) {}

    fn event(&self, event: &Event<'_>) {
        let mut visitor = MessageVisitor::default();
        event.record(&mut visitor);
        if visitor
            .message
            .contains("browser case wait expired while cleanup remained pending")
        {
            self.seen.store(true, Ordering::SeqCst);
        }
    }

    fn enter(&self, _span: &Id) {}

    fn exit(&self, _span: &Id) {}
}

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

/// Writes the stand-in CLI and returns its executable path and marker path.
fn write_stand_in(root: &Path) -> (PathBuf, PathBuf) {
    let marker = root.join("readiness-started");
    let source = SCRIPT.replacen("@MARKER@", &marker.display().to_string(), 1);
    let directory = Dir::open_ambient_dir(root, ambient_authority()).expect("the root should open");
    directory
        .write("stand-in", source)
        .expect("the stand-in should be writable");
    directory
        .set_permissions("stand-in", Permissions::from_mode(0o755))
        .expect("the stand-in should be executable");
    (root.join("stand-in"), marker)
}

/// The stand-in pool's construction inputs for the budget-expiry scenario.
struct ExpiryFixture {
    root: TempDir,
    executable: PathBuf,
    scratch: PathBuf,
    clock: Arc<ExpiryClock>,
    seen: Arc<AtomicBool>,
}

/// Creates the stand-in CLI and scratch roots under a temporary root.
fn expiry_fixture() -> ExpiryFixture {
    let root = TempDir::new().expect("the temporary root should exist");
    let (executable, marker) = write_stand_in(root.path());
    let scratch = root.path().join("scratch");
    Dir::create_ambient_dir_all(&scratch, ambient_authority())
        .expect("the scratch root should be creatable");
    Dir::create_ambient_dir_all(root.path().join("runtime"), ambient_authority())
        .expect("the runtime root should be creatable");
    let budget = Duration::from_secs(1);
    let clock = Arc::new(ExpiryClock::new(budget, marker));
    ExpiryFixture {
        root,
        executable,
        scratch,
        clock,
        seen: Arc::new(AtomicBool::new(false)),
    }
}

/// Builds a pool configured with the short expiry budget and injected clock.
fn expiry_pool(fixture: &ExpiryFixture, budget: Duration) -> BrowserViewPool {
    let executable_text = fixture.executable.display().to_string();
    let scratch_text = fixture.scratch.display().to_string();
    BrowserViewPool::construct_with_config(
        Arc::new(SystemEnvironment),
        Arc::clone(&fixture.clock) as Arc<dyn Clock>,
        SuppliedPaths {
            executable: Some(executable_text),
            chrome: None,
            scratch_root: Some(scratch_text),
        },
        |config| {
            config.runtime_root = fixture.root.path().join("runtime");
            config.browser_root = fixture.root.path().join("browsers");
            config.case_budget = budget;
            config.cleanup_budget = Duration::from_millis(400);
            config.readiness_budget = Duration::from_secs(30);
        },
    )
    .expect("the pool should construct")
}

/// Runs one check against the pool with the expiry tracing subscriber.
fn run_expiry_check(pool: &BrowserViewPool, seen: &Arc<AtomicBool>) -> CaseResult {
    with_default(
        ExpirySubscriber {
            seen: Arc::clone(seen),
        },
        || {
            Python::attach(|py| {
                let py_scenario = Py::new(
                    py,
                    PyScenario {
                        inner: expiry_scenario(),
                    },
                )
                .expect("the Python scenario should allocate");
                let py_contract = Py::new(
                    py,
                    PyContract {
                        inner: expiry_contract(),
                    },
                )
                .expect("the Python contract should allocate");
                let py_viewport = Py::new(
                    py,
                    PyViewport {
                        inner: expiry_viewport(),
                    },
                )
                .expect("the Python viewport should allocate");
                pool.check(
                    py,
                    py_scenario.bind(py).borrow(),
                    py_contract.bind(py).borrow(),
                    py_viewport.bind(py).borrow(),
                )
            })
        },
    )
    .expect("a budget expiry must return a case result")
}

/// The contract compiled for the budget-expiry scenario.
fn expiry_contract() -> Contract {
    Contract::from_galen(
        "@objects\n    checkout css #checkout\n\n= Checkout =\n    checkout:\n        width 240 \
         to 720 px\n",
        "galen-core-v1",
    )
    .expect("the contract should compile")
}

/// The scenario admitted for the budget-expiry scenario.
fn expiry_scenario() -> CoreScenario {
    CoreScenario::new(
        Url::new("http://127.0.0.1:9/control.html").expect("the URL should be admitted"),
        Selector::new("[data-test-ready]").expect("the selector should be admitted"),
        "budget-expiry",
        "width-v1",
    )
    .expect("the scenario should be admitted")
}

/// The viewport admitted for the budget-expiry scenario.
fn expiry_viewport() -> CoreViewport {
    CoreViewport::new(
        1280,
        800,
        Dpr::new(1.0).expect("the DPR should be admitted"),
    )
    .expect("the viewport should be admitted")
}

/// Asserts the expired check reports pending cleanup with leased evidence.
fn assert_expiry_result(result: &CaseResult, seen: &AtomicBool) {
    let reason = result.inner.reason();
    let detail = reason.detail().unwrap_or_default().to_owned();
    let evidence = result
        .inner
        .evidence()
        .cloned()
        .expect("a pending result must retain the leased session evidence");
    assert_eq!(
        reason.name(),
        "cleanup",
        "an expired caller wait must return a pending-cleanup result: reason={}, detail={detail}",
        reason.name()
    );
    assert!(
        detail.contains("cleanup is still pending"),
        "the pending-cleanup detail must be explicit: reason={}, detail={detail}",
        reason.name()
    );
    assert!(
        evidence.session.starts_with("gallus-"),
        "the pending result must carry the real session: {evidence:?}"
    );
    assert!(
        seen.load(Ordering::SeqCst),
        "the pending-expiry event must be recorded at the Python boundary"
    );
}

/// Runs the budget-expiry scenario in the calling process.
fn budget_expiry_scenario() {
    Python::initialize();
    let fixture = expiry_fixture();
    let budget = Duration::from_secs(1);
    let mut pool = expiry_pool(&fixture, budget);
    let result = run_expiry_check(&pool, &fixture.seen);
    assert_expiry_result(&result, &fixture.seen);
    for run in lock_state(&pool.state).drain() {
        run.cancel();
        drop(run.wait_completed());
    }
    Python::attach(|py| pool.close(py))
        .expect("closing the pool must wait for the bounded supervisor cleanup");
}

/// The ignored child scenario for the budget-expiry regression.
#[test]
#[ignore = "isolated child scenario for an_expired_python_check_reports_pending_cleanup"]
fn budget_expiry_isolated_child() { budget_expiry_scenario(); }

/// Runs the budget-expiry scenario in an isolated child process for subscriber
/// isolation.
#[test]
fn an_expired_python_check_reports_pending_cleanup() {
    run_isolated_child("pool::expiry_tests::budget_expiry_isolated_child");
}
