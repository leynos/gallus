//! Live browser lane for the agent-browser adapter.
//!
//! The lane serves the committed 720/721 fixtures, drives the real adapter
//! through three fresh cases, proves that a storage sentinel written by one
//! page is absent from the next fresh case, checks that a missing readiness
//! marker times out as an error within the budget, and demonstrates the
//! negative control: the same sentinel persists when one session is reused.
//! An adapter drain guard waits through an assertion unwind and drains before
//! survivor inspection. It is ignored in ordinary runs and selected by `make
//! width-browser`.

use std::{
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::{Duration, Instant},
};

use gallus::{
    agent_browser::{
        AgentBrowserAdapter,
        AgentBrowserConfig,
        CaseOwnership,
        DrainGuard,
        scan_owned_processes,
    },
    case::{CaseRequest, CaseResult, CaseStatus, Dpr, Scenario, Selector, Url, Viewport, check},
    contract::Contract,
};

use crate::{
    fixture_server::FixtureServer,
    test_support::{required, required_context},
};

#[path = "width_browser_reuse.rs"]
mod reuse;

const CENTRAL: &str =
    "@objects\n    checkout css #checkout\n\n= Checkout =\n    checkout:\n        width 240 to \
     720 px\n";
const AGENT_BROWSER_VERSION: &str = "0.45.0";
const CHROME_VERSION: &str = "159.0.8154.6";

struct Paths {
    executable: PathBuf,
    chrome: PathBuf,
    fixtures: PathBuf,
    scratch: PathBuf,
}

fn repository_root() -> PathBuf { PathBuf::from(env!("CARGO_MANIFEST_DIR")) }

fn resolve_paths() -> Result<Paths, String> {
    let root = repository_root();
    let executable = root.join("target/agent-browser-tools/node_modules/.bin/agent-browser");
    let chrome = root.join(format!(
        "target/chrome-for-testing/{CHROME_VERSION}/chrome-linux64/chrome"
    ));
    if !executable.exists() {
        return Err(format!(
            "{} is missing; provision agent-browser with `make width-agent-browser`",
            executable.display()
        ));
    }
    if !chrome.exists() {
        return Err(format!(
            "{} is missing; provision the pinned browser with `make width-tools`",
            chrome.display()
        ));
    }
    check_version(&executable)?;
    Ok(Paths {
        executable,
        chrome,
        fixtures: root.join("tests/fixtures/width"),
        scratch: root.join("target/agent-browser-cases"),
    })
}

fn check_version(executable: &Path) -> Result<(), String> {
    let output = Command::new(executable)
        .arg("--version")
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .stdin(Stdio::null())
        .output()
        .map_err(|error| format!("cannot run {}: {error}", executable.display()))?;
    let version = String::from_utf8_lossy(&output.stdout).trim().to_owned();
    if version == format!("agent-browser {AGENT_BROWSER_VERSION}") {
        Ok(())
    } else {
        Err(format!(
            "agent-browser is {version:?}; the pinned version is {AGENT_BROWSER_VERSION:?}"
        ))
    }
}

fn case(adapter: &AgentBrowserAdapter, url: String, ready: &str, fixture: &str) -> CaseResult {
    let contract = Contract::from_galen(CENTRAL, "galen-core-v1")
        .expect("the central contract should compile");
    let scenario = Scenario::new(
        Url::new(url).expect("the served URL is admitted"),
        Selector::new(ready).expect("the readiness selector is admitted"),
        fixture,
        "width-v1",
    )
    .expect("the scenario is admitted");
    let viewport = Viewport::new(1280, 800, Dpr::new(1.0).expect("1.0 is admitted"))
        .expect("the viewport is admitted");
    let request = CaseRequest {
        contract: &contract,
        scenario: &scenario,
        viewport,
    };
    check(adapter, &request)
}

fn session_names(results: &[&CaseResult]) -> Vec<String> {
    results
        .iter()
        .filter_map(|result| result.evidence().map(|evidence| evidence.session.clone()))
        .collect()
}

#[test]
#[ignore = "drives a real browser; run via make width-browser"]
fn width_browser_fresh_sessions_and_isolation() {
    let paths = required(resolve_paths());
    let server = required_context(
        FixtureServer::start(paths.fixtures.clone()),
        "cannot start the fixture server",
    );
    let adapter = AgentBrowserAdapter::new(
        AgentBrowserConfig::new(paths.executable.clone(), paths.scratch.clone())
            .with_chrome(paths.chrome.clone()),
    );
    let guard: DrainGuard = adapter.drain_guard();
    let mut sessions = assert_verdicts(&adapter, &server);
    sessions.extend(assert_storage_isolation(&adapter, &server));
    sessions.extend(assert_transforms_rejected(&adapter, &server));
    sessions.push(assert_missing_marker(&adapter, &server));
    guard.drain();
    assert_no_survivors(&sessions);
    drop(guard);
    let reused = reuse::reused_session(&paths, &server);
    assert_eq!(
        reused.as_deref(),
        Some("1"),
        "reusing one session must expose the sentinel, proving the isolation test is meaningful"
    );
}

fn assert_verdicts(adapter: &AgentBrowserAdapter, server: &FixtureServer) -> Vec<String> {
    let control = case(
        adapter,
        server.url("control.html"),
        "[data-test-ready]",
        "control",
    );
    assert_eq!(
        control.status(),
        CaseStatus::Passed,
        "the control page must pass: {:?}",
        control.reason()
    );
    assert_eq!(control.measured(), Some(720), "the control width");
    let seeded = case(
        adapter,
        server.url("seeded.html"),
        "[data-test-ready]",
        "seeded",
    );
    assert_eq!(
        seeded.status(),
        CaseStatus::Failed,
        "the seeded page must fail: {:?}",
        seeded.reason()
    );
    assert_eq!(
        seeded.reason().distance(),
        Some(1),
        "the seeded excess must be one pixel"
    );
    let repeated = case(
        adapter,
        server.url("control.html"),
        "[data-test-ready]",
        "control-again",
    );
    assert_eq!(
        repeated.status(),
        CaseStatus::Passed,
        "the control page must pass again"
    );
    let sessions = session_names(&[&control, &seeded, &repeated]);
    let unique: std::collections::BTreeSet<&String> = sessions.iter().collect();
    assert_eq!(
        unique.len(),
        sessions.len(),
        "every case must use a distinct session: {sessions:?}"
    );
    sessions
}

fn assert_storage_isolation(adapter: &AgentBrowserAdapter, server: &FixtureServer) -> Vec<String> {
    let sentinel = case(
        adapter,
        server.url("sentinel.html"),
        "[data-test-ready]",
        "sentinel",
    );
    assert_eq!(
        sentinel.status(),
        CaseStatus::Passed,
        "the sentinel page must complete a measurement: {:?}",
        sentinel.reason()
    );
    assert_eq!(
        sentinel.storage_sentinel(),
        Some("1"),
        "the sentinel page must write its marker"
    );
    let after = case(
        adapter,
        server.url("control.html"),
        "[data-test-ready]",
        "after-sentinel",
    );
    assert_eq!(
        after.status(),
        CaseStatus::Passed,
        "the second page must complete a measurement: {:?}",
        after.reason()
    );
    assert_eq!(
        after.storage_sentinel(),
        None,
        "a fresh case must not see the previous case's storage"
    );
    session_names(&[&sentinel, &after])
}

/// The transform guard must reject a real transformed element and a real
/// transformed ancestor as capability failures, not silently measure them.
fn assert_transforms_rejected(
    adapter: &AgentBrowserAdapter,
    server: &FixtureServer,
) -> Vec<String> {
    let element = case(
        adapter,
        server.url("transformed-element.html"),
        "[data-test-ready]",
        "transformed-element",
    );
    assert_eq!(
        element.status(),
        CaseStatus::Inconclusive,
        "a transformed element must be inconclusive: {:?}",
        element.reason()
    );
    assert_eq!(
        element.reason().name(),
        "capability",
        "a transformed element is a capability failure, not a measurement"
    );
    let ancestor = case(
        adapter,
        server.url("transformed-ancestor.html"),
        "[data-test-ready]",
        "transformed-ancestor",
    );
    assert_eq!(
        ancestor.status(),
        CaseStatus::Inconclusive,
        "a transformed ancestor must be inconclusive: {:?}",
        ancestor.reason()
    );
    assert_eq!(
        ancestor.reason().name(),
        "capability",
        "a transformed ancestor is a capability failure, not a measurement"
    );
    session_names(&[&element, &ancestor])
}

fn assert_missing_marker(adapter: &AgentBrowserAdapter, server: &FixtureServer) -> String {
    let started = Instant::now();
    let missing = case(
        adapter,
        server.url("control.html"),
        "[data-test-never]",
        "missing-marker",
    );
    assert_eq!(
        missing.status(),
        CaseStatus::Error,
        "a missing readiness marker is an error"
    );
    assert!(
        started.elapsed() < Duration::from_secs(35),
        "the missing-marker case must finish within the bounded budget, took {:?}",
        started.elapsed()
    );
    session_names(&[&missing])
        .into_iter()
        .next()
        .expect("the missing-marker case must own a session")
}

fn assert_no_survivors(sessions: &[String]) {
    for name in sessions {
        // The verification uses the same evidence the adapter does: the
        // daemon detaches into its own session and Chrome carries the session
        // only in its environment, so a command-line match would both miss the
        // real workload and libel an unrelated process. Paths are unnecessary
        // here because agent-browser sets the session label as an exact
        // environment value on every workload process.
        let ownership = CaseOwnership::new(name, name, Vec::new());
        let scan = scan_owned_processes(&ownership).expect("process inspection must be available");
        assert!(
            scan.owned.is_empty() && scan.unverified.is_empty(),
            "the owned session {name} left processes behind: {scan:?}"
        );
    }
}
