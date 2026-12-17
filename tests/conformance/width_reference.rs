//! Live real-page width reference through the pinned Galen/Selenium reader.
//!
//! This lane is ignored in ordinary runs and selected by `make
//! width-reference`. It serves the committed control and seeded fixtures on an
//! ephemeral loopback port, drives the development-only Java adapter against a
//! private Chrome session, and requires an independent 720/pass and 721/fail
//! verdict at 1280 x 800 with device pixel ratio 1. Browser, driver, Java, OS,
//! font, and fixture identities are written to
//! `target/width-reference/evidence.json` for review.

use std::{
    process::{Child, Command, Stdio},
    sync::atomic::{AtomicU64, Ordering},
    time::Duration,
};

use camino::{Utf8Path, Utf8PathBuf};
use cap_std::{ambient_authority, fs::Dir};
use serde_json::{Value, json};
use wait_timeout::ChildExt;

use crate::{
    fixture_server::FixtureServer,
    java::JavaInstallation,
    manifest::sha256_hex,
    test_support::{required, required_context},
};

#[path = "width_reference_evidence.rs"]
mod evidence;

/// The pinned Chrome for Testing release.
pub(super) const CHROME_VERSION: &str = "159.0.8154.6";
/// The full contract source both readers must agree on.
pub(super) const CONTRACT_SOURCE: &str =
    "@objects\n    checkout css #checkout\n\n= Checkout =\n    checkout:\n        width 240 to \
     720 px\n";
/// The predicate line the Java reader validates.
pub(super) const CONTRACT_SPEC: &str = "width 240 to 720 px";
/// The reference layout viewport width in CSS pixels.
pub(super) const VIEWPORT_WIDTH: i64 = 1280;
/// The reference layout viewport height in CSS pixels.
pub(super) const VIEWPORT_HEIGHT: i64 = 800;
/// The reference device pixel ratio.
pub(super) const VIEWPORT_DPR: f64 = 1.0;
/// The native probe's parent deadline.
const PROBE_DEADLINE: Duration = Duration::from_secs(90);
/// The record of identities produced by this lane.
pub(super) const EVIDENCE_PATH: &str = "target/width-reference/evidence.json";

static NEXT_RUN: AtomicU64 = AtomicU64::new(0);

pub(super) fn repository_root() -> Utf8PathBuf { Utf8PathBuf::from(env!("CARGO_MANIFEST_DIR")) }

/// Paths the probe needs, resolved once and checked before use.
struct ProbePaths {
    pub(super) java: Utf8PathBuf,
    build_dir: Utf8PathBuf,
    pub(super) chrome: Utf8PathBuf,
    pub(super) driver: Utf8PathBuf,
    fixtures: Utf8PathBuf,
}

fn resolve_probe_paths() -> Result<ProbePaths, String> {
    let root = repository_root();
    let build_dir = root.join("target/galen-oracle");
    let installation = JavaInstallation::from_build_dir(&build_dir)
        .map_err(|error| format!("cannot resolve the oracle installation: {error}"))?;
    let tools = root.join("target/chrome-for-testing").join(CHROME_VERSION);
    let chrome = tools.join("chrome-linux64/chrome");
    let driver = tools.join("chromedriver-linux64/chromedriver");
    for path in [&chrome, &driver] {
        if !path.exists() {
            return Err(format!(
                "{path} is missing; provision the pinned browser with `make width-tools`"
            ));
        }
    }
    Ok(ProbePaths {
        java: installation.java,
        build_dir: installation.build_dir,
        chrome,
        driver,
        fixtures: root.join("tests/fixtures/width"),
    })
}

/// One committed fixture and its recorded digest.
struct Fixture {
    pub(super) name: String,
    pub(super) digest: String,
}

fn load_fixtures(paths: &ProbePaths) -> Result<Vec<Fixture>, String> {
    let dir = Dir::open_ambient_dir(&paths.fixtures, ambient_authority())
        .map_err(|error| format!("cannot open {}: {error}", paths.fixtures))?;
    let text = dir
        .read_to_string("manifest.json")
        .map_err(|error| format!("cannot read the fixture manifest: {error}"))?;
    let manifest: Value = serde_json::from_str(&text)
        .map_err(|error| format!("malformed fixture manifest: {error}"))?;
    let entries = manifest
        .get("fixtures")
        .and_then(Value::as_object)
        .ok_or_else(|| "the fixture manifest has no fixtures".to_owned())?;
    entries
        .iter()
        .map(|(name, entry)| {
            let file = entry
                .get("path")
                .and_then(Value::as_str)
                .ok_or_else(|| format!("fixture {name} has no path"))?;
            let recorded = entry
                .get("sha256")
                .and_then(Value::as_str)
                .ok_or_else(|| format!("fixture {name} has no digest"))?;
            let bytes = dir
                .read(file)
                .map_err(|error| format!("cannot read fixture {name}: {error}"))?;
            let actual = sha256_hex(&bytes);
            if actual != recorded {
                return Err(format!(
                    "fixture {name} is {actual}, the manifest records {recorded}"
                ));
            }
            Ok(Fixture {
                name: name.clone(),
                digest: actual,
            })
        })
        .collect()
}

fn fixture<'a>(fixtures: &'a [Fixture], name: &str) -> &'a Fixture {
    fixtures
        .iter()
        .find(|candidate| candidate.name == name)
        .expect("the fixture manifest should contain the requested fixture")
}

/// One probe process and its parsed response.
struct ProbeOutcome {
    pub(super) pid: u32,
    pub(super) response: Value,
}

#[test]
#[ignore = "drives a local Chrome session; run via make width-reference"]
fn width_reference_control_passes_and_seeded_fails() {
    let paths = required(resolve_probe_paths());
    let fixtures = required(load_fixtures(&paths));
    let server = required_context(
        FixtureServer::start(paths.fixtures.clone().into_std_path_buf()),
        "cannot start the fixture server",
    );
    let control = probe_fixture(&paths, &server, fixture(&fixtures, "control"));
    let seeded = probe_fixture(&paths, &server, fixture(&fixtures, "seeded"));
    evidence::assert_control(&control.response);
    evidence::assert_seeded(&seeded.response);
    assert!(
        control.pid != seeded.pid,
        "each probe must run in its own process; both used pid {}",
        control.pid
    );
    let document = evidence::evidence_document(&paths, &fixtures, &control, &seeded);
    required_context(
        evidence::write_evidence(&document),
        "cannot write probe evidence",
    );
}

fn probe_fixture(paths: &ProbePaths, server: &FixtureServer, fixture: &Fixture) -> ProbeOutcome {
    let url = server.url(&format!("{}.html", fixture.name));
    let run_dir = fresh_run_dir();
    let request = request_document(paths, &url);
    write_request(&run_dir, &request);
    let child = launch(paths, &run_dir);
    let (pid, status) = wait_for(child, &run_dir);
    if !status.success() {
        // The Java main has exited, but a failed driver.quit() can leave
        // Chrome descendants in the probe's process group. The group-kill
        // outcome is included so a failed cleanup is not silent.
        let group = kill_process_group(pid);
        let stderr = read_text(&run_dir, "stderr.log");
        panic!("the real-page probe failed with {status}: {stderr}; group kill: {group:?}");
    }
    let text = read_text(&run_dir, "response.json");
    let response = required_context(
        serde_json::from_str(&text),
        "the real-page response is not valid JSON",
    );
    ProbeOutcome { pid, response }
}

fn fresh_run_dir() -> Utf8PathBuf {
    let root = repository_root().join("target/real-page");
    required_context(
        Dir::create_ambient_dir_all(&root, ambient_authority()),
        "cannot create target/real-page",
    );
    let serial = NEXT_RUN.fetch_add(1, Ordering::Relaxed);
    let name = format!("run-{}-{serial}", std::process::id());
    let path = root.join(name);
    required_context(
        Dir::create_ambient_dir_all(&path, ambient_authority()),
        "cannot create the probe run directory",
    );
    required_context(
        Dir::create_ambient_dir_all(path.join("home"), ambient_authority()),
        "cannot create the probe home directory",
    );
    path
}

fn request_document(paths: &ProbePaths, url: &str) -> Value {
    json!({
        "protocol": "gallus.real-page/1",
        "url": url,
        "objectName": "checkout",
        "objectSelector": "#checkout",
        "readySelector": "[data-test-ready]",
        "spec": CONTRACT_SPEC,
        "chromeBinary": paths.chrome.as_str(),
        "chromeDriver": paths.driver.as_str(),
        "viewport": {
            "width": VIEWPORT_WIDTH,
            "height": VIEWPORT_HEIGHT,
            "dpr": VIEWPORT_DPR,
        },
        "deadlineMillis": 60_000,
    })
}

fn write_request(run_dir: &Utf8Path, request: &Value) {
    let text = required_context(
        serde_json::to_string(request),
        "cannot encode the probe request",
    );
    let dir = required_context(
        Dir::open_ambient_dir(run_dir, ambient_authority()),
        "cannot open the probe run directory",
    );
    required_context(
        dir.write("request.json", text),
        "cannot write the probe request",
    );
}

fn launch(paths: &ProbePaths, run_dir: &Utf8Path) -> Child {
    let stdout = create_stdio(run_dir, "stdout.log");
    let stderr = create_stdio(run_dir, "stderr.log");
    let class_path = format!(
        "{}/*:{}",
        paths.build_dir.join("lib"),
        paths.build_dir.join("classes")
    );
    let mut command = Command::new(paths.java.as_std_path());
    command
        .arg(format!("-Duser.home={}", run_dir.join("home")))
        .arg("-Djava.awt.headless=true")
        .arg("-Duser.language=en")
        .arg("-Duser.country=GB")
        .arg("-Duser.timezone=UTC")
        .arg("-Dfile.encoding=UTF-8")
        .arg("-cp")
        .arg(class_path)
        .arg("gallus.oracle.RealPageMain")
        .arg(run_dir.join("request.json"))
        .arg(run_dir.join("response.json"))
        .current_dir(run_dir.as_std_path())
        .env_clear()
        .stdin(Stdio::null())
        .stdout(stdout)
        .stderr(stderr);
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt as _;
        command.process_group(0);
    }
    required_context(command.spawn(), "cannot start the real-page probe")
}

fn create_stdio(run_dir: &Utf8Path, name: &str) -> Stdio {
    let dir = required_context(
        Dir::open_ambient_dir(run_dir, ambient_authority()),
        "cannot open the probe run directory",
    );
    Stdio::from(required_context(
        dir.create(name).map(cap_std::fs::File::into_std),
        "cannot create probe standard streams",
    ))
}

fn wait_for(mut child: Child, run_dir: &Utf8Path) -> (u32, std::process::ExitStatus) {
    let pid = child.id();
    let waited = match child.wait_timeout(PROBE_DEADLINE) {
        Ok(waited) => waited,
        Err(error) => {
            // A wait error leaves the child's state unknown, so the probe is
            // terminated and reaped before the panic reports both the error and
            // the cleanup outcome, so a failed kill is not silently lost.
            let cleanup = cleanup_probe(&mut child, pid);
            panic!("cannot wait for the probe: {error}; {cleanup}");
        }
    };
    waited.map_or_else(
        || {
            let cleanup = cleanup_probe(&mut child, pid);
            let stderr = read_text(run_dir, "stderr.log");
            panic!("the real-page probe exceeded {PROBE_DEADLINE:?}: {stderr}; {cleanup}");
        },
        |status| (pid, status),
    )
}

/// Terminates and reaps the probe, describing what succeeded or failed.
fn cleanup_probe(child: &mut Child, pid: u32) -> String {
    // Collect each outcome as a description, then report the whole set. A
    // single joined check keeps the control flow flat.
    let outcomes = [
        (
            "group",
            kill_process_group(pid).err().map(|e| e.to_string()),
        ),
        ("kill", child.kill().err().map(|e| e.to_string())),
        ("reap", child.wait().err().map(|e| e.to_string())),
    ];
    let failures: Vec<String> = outcomes
        .iter()
        .filter_map(|(step, failure)| failure.as_ref().map(|error| format!("{step}: {error}")))
        .collect();
    if failures.is_empty() {
        "the probe was killed and reaped".to_owned()
    } else {
        format!("probe cleanup failed: {}", failures.join("; "))
    }
}

#[cfg(unix)]
fn kill_process_group(pid: u32) -> std::io::Result<()> {
    let status = Command::new("kill")
        .arg("-KILL")
        .arg(format!("-{pid}"))
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()?;
    if status.success() {
        Ok(())
    } else {
        Err(std::io::Error::other(format!("kill exited with {status}")))
    }
}

#[cfg(not(unix))]
fn kill_process_group(_pid: u32) -> std::io::Result<()> { Ok(()) }

fn read_text(run_dir: &Utf8Path, name: &str) -> String {
    let Ok(dir) = Dir::open_ambient_dir(run_dir, ambient_authority()) else {
        return String::new();
    };
    dir.read_to_string(name).unwrap_or_default()
}
