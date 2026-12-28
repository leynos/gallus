//! Fixture and stand-in CLI support for the Python pool budget-expiry test.
//!
//! Kept separate so the budget-expiry regression stays within the module size
//! limit while sharing one deterministic clock, close gate and stand-in script.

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
use tempfile::TempDir;
use tracing::{
    Event,
    Metadata,
    Subscriber,
    field::{Field, Visit},
    span::{Attributes, Id, Record},
};

use super::{BrowserViewPool, SuppliedPaths};
use crate::{clock::Clock, scratch::SystemEnvironment};

/// The whole-case budget whose injected expiry the caller observes.
const CASE_BUDGET: Duration = Duration::from_secs(60);
/// The cleanup reserve, leaving a five-second measurement allowance so setup
/// completes under host load while the supervisor still gets a generous
/// tolerance within its own teardown grace.
const CLEANUP_BUDGET: Duration = Duration::from_secs(55);
/// The readiness wait advertised to the stand-in CLI.
const READINESS_BUDGET: Duration = Duration::from_secs(30);

/// A stand-in CLI returning valid setup rows, blocking in readiness, and
/// holding its close invocation until the release gate is written.
const SCRIPT: &str = r#"#!/usr/bin/env python3
import json, os, sys, time
HANDOFF = "@HANDOFF@"
args = sys.argv[1:]
if "close" in args:
    if os.path.exists(os.path.join(HANDOFF, "gate-close")):
        open(os.path.join(HANDOFF, "close-waiting"), "w").close()
        while not os.path.exists(os.path.join(HANDOFF, "release-close")):
            time.sleep(0.01)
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
/// once the stand-in reaches readiness. The native supervisor uses its own
/// system clock and is held by the stand-in's gated close until the test
/// releases it, so expiry does not race native completion.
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
pub(super) struct ExpirySubscriber {
    /// Set when the pending-expiry warning event is observed.
    pub(super) seen: Arc<AtomicBool>,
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

/// Escapes a path for embedding in the stand-in Python string literals.
fn path_text(path: &Path) -> String {
    path.display()
        .to_string()
        .replace('\\', "\\\\")
        .replace('"', "\\\"")
}

/// Writes the stand-in CLI and its close gate under `root`.
fn write_stand_in(root: &Path) -> (PathBuf, PathBuf, PathBuf) {
    let marker = root.join("readiness-started");
    let handoff = root.join("handoff");
    Dir::create_ambient_dir_all(&handoff, ambient_authority())
        .expect("the handoff directory should exist");
    let handoff_dir = Dir::open_ambient_dir(&handoff, ambient_authority())
        .expect("the handoff directory should open");
    handoff_dir
        .write("gate-close", b"")
        .expect("the close gate should be writable");
    let source = SCRIPT
        .replacen("@HANDOFF@", &path_text(&handoff), 1)
        .replacen("@MARKER@", &path_text(&marker), 1);
    let directory = Dir::open_ambient_dir(root, ambient_authority()).expect("the root should open");
    directory
        .write("stand-in", source)
        .expect("the stand-in should be writable");
    directory
        .set_permissions("stand-in", Permissions::from_mode(0o755))
        .expect("the stand-in should be executable");
    (root.join("stand-in"), marker, handoff)
}

/// The stand-in pool's construction inputs for the budget-expiry scenario.
pub(super) struct ExpiryFixture {
    root: TempDir,
    executable: PathBuf,
    scratch: PathBuf,
    /// Directory shared with the stand-in CLI for gate and marker files.
    pub(super) handoff: PathBuf,
    clock: Arc<ExpiryClock>,
    /// Records whether the pending-expiry warning was observed.
    pub(super) seen: Arc<AtomicBool>,
}

impl ExpiryFixture {
    /// Returns the marker the stand-in writes when its close is gated.
    pub(super) fn close_waiting(&self) -> PathBuf { self.handoff.join("close-waiting") }
}

/// Creates the stand-in CLI and scratch roots under a temporary root.
pub(super) fn expiry_fixture() -> ExpiryFixture {
    let root = TempDir::new().expect("the temporary root should exist");
    let (executable, marker, handoff) = write_stand_in(root.path());
    let scratch = root.path().join("scratch");
    Dir::create_ambient_dir_all(&scratch, ambient_authority())
        .expect("the scratch root should be creatable");
    Dir::create_ambient_dir_all(root.path().join("runtime"), ambient_authority())
        .expect("the runtime root should be creatable");
    let clock = Arc::new(ExpiryClock::new(CASE_BUDGET, marker));
    ExpiryFixture {
        root,
        executable,
        scratch,
        handoff,
        clock,
        seen: Arc::new(AtomicBool::new(false)),
    }
}

/// Builds a pool configured with the short expiry budget and injected clock.
pub(super) fn expiry_pool(fixture: &ExpiryFixture) -> BrowserViewPool {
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
            config.case_budget = CASE_BUDGET;
            config.cleanup_budget = CLEANUP_BUDGET;
            config.readiness_budget = READINESS_BUDGET;
        },
    )
    .expect("the pool should construct")
}

/// The contract compiled for the budget-expiry scenario.
pub(super) fn expiry_contract() -> Contract {
    Contract::from_galen(
        "@objects\n    checkout css #checkout\n\n= Checkout =\n    checkout:\n        width 240 \
         to 720 px\n",
        "galen-core-v1",
    )
    .expect("the contract should compile")
}

/// The scenario admitted for the budget-expiry scenario.
pub(super) fn expiry_scenario() -> CoreScenario {
    CoreScenario::new(
        Url::new("http://127.0.0.1:9/control.html").expect("the URL should be admitted"),
        Selector::new("[data-test-ready]").expect("the selector should be admitted"),
        "budget-expiry",
        "width-v1",
    )
    .expect("the scenario should be admitted")
}

/// The viewport admitted for the budget-expiry scenario.
pub(super) fn expiry_viewport() -> CoreViewport {
    CoreViewport::new(
        1280,
        800,
        Dpr::new(1.0).expect("the DPR should be admitted"),
    )
    .expect("the viewport should be admitted")
}
