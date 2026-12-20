//! The session-reuse negative control for the live browser lane.
//!
//! This deliberately keeps one agent-browser session across two navigations
//! and reads the storage marker afterwards. The marker must survive reuse, so
//! the fresh-session isolation check is meaningful rather than vacuous.

use std::{
    io::Write as _,
    path::PathBuf,
    process::{Command, Stdio},
};

use cap_std::{ambient_authority, fs::Dir};
use serde_json::{Value, json};

use super::Paths;
use crate::{fixture_server::FixtureServer, test_support::required_context};

static REUSE_SERIAL: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// One deliberately reused session for the isolation negative control.
struct ReuseSession {
    executable: PathBuf,
    chrome: PathBuf,
    session: String,
    namespace: String,
    home: PathBuf,
    runtime: PathBuf,
    scratch: PathBuf,
}

impl ReuseSession {
    fn new(paths: &Paths) -> Self {
        let serial = REUSE_SERIAL.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let unique = format!("{}-{serial}", std::process::id());
        let home = paths.scratch.join(format!("reuse-{unique}"));
        let runtime = std::env::temp_dir().join(format!("gallus-r-{unique}"));
        for directory in [&home, &runtime] {
            required_context(
                Dir::create_ambient_dir_all(directory, ambient_authority()),
                "cannot create the reuse home",
            );
        }
        Self {
            executable: paths.executable.clone(),
            chrome: paths.chrome.clone(),
            session: format!("gallus-reuse-{unique}"),
            namespace: format!("gallus-reuse-{unique}"),
            home,
            runtime,
            scratch: paths.scratch.clone(),
        }
    }

    fn run(&self, server: &FixtureServer) -> std::process::Output {
        let commands = json!([
            ["open"],
            ["set", "viewport", "1280", "800", "1"],
            ["navigate", server.url("sentinel.html")],
            [
                "wait",
                "[data-test-ready]",
                "--state",
                "visible",
                "--timeout",
                "10000"
            ],
            ["navigate", server.url("control.html")],
            [
                "wait",
                "[data-test-ready]",
                "--state",
                "visible",
                "--timeout",
                "10000"
            ],
            ["eval", "localStorage.getItem('gallus-sentinel')"]
        ]);
        let stdin = serde_json::to_vec(&commands).expect("the reuse request should encode");
        let mut command = Command::new(&self.executable);
        command
            .arg("--session")
            .arg(&self.session)
            .arg("--namespace")
            .arg(&self.namespace)
            .arg("--no-auto-connect")
            .arg("--executable-path")
            .arg(&self.chrome)
            .arg("batch")
            .arg("--json")
            .arg("--bail")
            .env_clear()
            .env("HOME", self.home.display().to_string())
            .env("TMPDIR", self.runtime.display().to_string())
            .env("XDG_RUNTIME_DIR", self.runtime.display().to_string())
            .env(
                "AGENT_BROWSER_SOCKET_DIR",
                self.runtime.display().to_string(),
            )
            .env("PATH", "/usr/bin:/bin")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        command
            .spawn()
            .and_then(|mut child| {
                if let Some(mut input) = child.stdin.take() {
                    input.write_all(&stdin)?;
                }
                child.wait_with_output()
            })
            .expect("the reuse session should run")
    }

    fn close(&self) {
        drop(
            Command::new(&self.executable)
                .arg("--session")
                .arg(&self.session)
                .arg("--namespace")
                .arg(&self.namespace)
                .arg("close")
                .env_clear()
                .env("HOME", self.home.display().to_string())
                .env("TMPDIR", self.runtime.display().to_string())
                .env("XDG_RUNTIME_DIR", self.runtime.display().to_string())
                .env(
                    "AGENT_BROWSER_SOCKET_DIR",
                    self.runtime.display().to_string(),
                )
                .env("PATH", "/usr/bin:/bin")
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status(),
        );
    }

    fn cleanup(&self) {
        for (root, path) in [
            (self.scratch.as_path(), self.home.as_path()),
            (std::env::temp_dir().as_path(), self.runtime.as_path()),
        ] {
            if let (Ok(directory), Some(name)) = (
                Dir::open_ambient_dir(root, ambient_authority()),
                path.file_name().and_then(|name| name.to_str()),
            ) {
                drop(directory.remove_dir_all(name));
            }
        }
    }
}

impl Drop for ReuseSession {
    fn drop(&mut self) {
        self.close();
        self.cleanup();
    }
}

pub(super) fn reused_session(paths: &Paths, server: &FixtureServer) -> Option<String> {
    let reuse = ReuseSession::new(paths);
    let output = reuse.run(server);
    parse_reuse_sentinel(&output.stdout)
}

fn parse_reuse_sentinel(stdout: &[u8]) -> Option<String> {
    assert_eq!(
        stdout.first(),
        Some(&b'['),
        "the reuse batch must answer an array: {}",
        String::from_utf8_lossy(stdout)
    );
    let rows: Vec<Value> = serde_json::from_slice(stdout).expect("the reuse rows are JSON");
    rows.last()
        .and_then(|row| row.get("result"))
        .and_then(|result| result.get("result"))
        .and_then(Value::as_str)
        .map(str::to_owned)
}
