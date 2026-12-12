//! Assertions and evidence for the real-page width reference lane.
//!
//! The reference lane's verdicts and identities are checked here, away from
//! process launch. Every assertion names the measured value it compares, and
//! the evidence document records the browser, driver, Java, OS, font, and
//! fixture identities that a reviewer needs to reproduce the run.

use std::{
    io::Read as _,
    process::{Command, Stdio},
    time::{SystemTime, UNIX_EPOCH},
};

use cap_std::{ambient_authority, fs::Dir};
use serde_json::{Value, json};

use super::{
    CHROME_VERSION,
    CONTRACT_SOURCE,
    EVIDENCE_PATH,
    Fixture,
    ProbeOutcome,
    ProbePaths,
    VIEWPORT_DPR,
    VIEWPORT_HEIGHT,
    VIEWPORT_WIDTH,
    repository_root,
};
use crate::{manifest::sha256_hex, test_support::required_option};

pub(super) fn assert_control(response: &Value) {
    assert_viewport(response);
    assert_object(response, 720);
    assert_eq!(
        verdict_kind(response),
        "passed",
        "the control page must pass Galen's width validation"
    );
}

pub(super) fn assert_seeded(response: &Value) {
    assert_viewport(response);
    assert_object(response, 721);
    assert_eq!(
        verdict_kind(response),
        "failed",
        "the seeded page must fail Galen's width validation"
    );
    assert_eq!(
        verdict_reason(response),
        "out_of_range",
        "the seeded failure must be a range violation"
    );
    let messages = verdict_messages(response).join(" ");
    assert!(
        messages.contains("721") && messages.contains("240 to 720"),
        "the seeded verdict should name 721 and the 240 to 720 range, got {messages:?}"
    );
}

fn assert_viewport(response: &Value) {
    let viewport = required_option(response.get("observed_viewport"), "observed viewport");
    assert_eq!(
        number(viewport, "width"),
        VIEWPORT_WIDTH,
        "the observed viewport width must equal the request"
    );
    assert_eq!(
        number(viewport, "height"),
        VIEWPORT_HEIGHT,
        "the observed viewport height must equal the request"
    );
    assert!(
        number_float(viewport, "dpr")
            .total_cmp(&VIEWPORT_DPR)
            .is_eq(),
        "the observed device pixel ratio must equal the request"
    );
    assert_eq!(
        number_float(viewport, "scroll_x"),
        0.0,
        "the observed page must not be scrolled horizontally"
    );
    assert_eq!(
        number_float(viewport, "scroll_y"),
        0.0,
        "the observed page must not be scrolled vertically"
    );
}

fn assert_object(response: &Value, expected_width: i64) {
    let object = required_option(response.get("object"), "object observation");
    assert_eq!(
        object.get("present").and_then(Value::as_bool),
        Some(true),
        "the checkout object must be present"
    );
    assert_eq!(
        object.get("displayed").and_then(Value::as_bool),
        Some(true),
        "the checkout object must be displayed"
    );
    assert_eq!(
        object.get("selection_count").and_then(Value::as_u64),
        Some(1),
        "the selected object must be unique"
    );
    let galen = required_option(object.get("galen_rect"), "Galen rectangle");
    assert_eq!(
        number(galen, "width"),
        expected_width,
        "Galen's integer rectangle must report the declared border-box width"
    );
    let raw = required_option(object.get("raw_rect"), "raw rectangle");
    let expected_raw = f64::from(
        u32::try_from(expected_width).expect("the expected width fits the 32-bit domain"),
    );
    assert!(
        number_float(raw, "width").total_cmp(&expected_raw).is_eq(),
        "the browser's raw rectangle must agree with Galen's integer width"
    );
}

fn verdict_kind(response: &Value) -> &str {
    response
        .get("verdict")
        .and_then(|verdict| verdict.get("kind"))
        .and_then(Value::as_str)
        .unwrap_or("")
}

fn verdict_reason(response: &Value) -> &str {
    response
        .get("verdict")
        .and_then(|verdict| verdict.get("reason"))
        .and_then(Value::as_str)
        .unwrap_or("")
}

fn verdict_messages(response: &Value) -> Vec<String> {
    response
        .get("verdict")
        .and_then(|verdict| verdict.get("messages"))
        .and_then(Value::as_array)
        .map_or_else(Vec::new, |messages| {
            messages
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_owned)
                .collect()
        })
}

fn number(value: &Value, field: &str) -> i64 {
    value
        .get(field)
        .and_then(Value::as_i64)
        .expect("the probe response should contain the integer field")
}

fn number_float(value: &Value, field: &str) -> f64 {
    value
        .get(field)
        .and_then(Value::as_f64)
        .expect("the probe response should contain the numeric field")
}

pub(super) fn evidence_document(
    paths: &ProbePaths,
    fixtures: &[Fixture],
    control: &ProbeOutcome,
    seeded: &ProbeOutcome,
) -> Value {
    let generated_at = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |duration| duration.as_secs());
    json!({
        "format": "gallus.width-reference-evidence/1",
        "generated_at": generated_at,
        "contract_sha256": sha256_hex(CONTRACT_SOURCE.as_bytes()),
        "chrome_version": CHROME_VERSION,
        "chrome_binary": paths.chrome.as_str(),
        "driver_binary": paths.driver.as_str(),
        "java": control.response.get("runtime").cloned().unwrap_or(Value::Null),
        "fonts": font_identity(),
        "os_release": os_release(),
        "fixtures": fixtures
            .iter()
            .map(|fixture| json!({"name": fixture.name, "sha256": fixture.digest}))
            .collect::<Vec<_>>(),
        "runs": [
            {"fixture": "control", "pid": control.pid, "response": control.response},
            {"fixture": "seeded", "pid": seeded.pid, "response": seeded.response},
        ],
    })
}

fn font_identity() -> Value {
    let output = Command::new("fc-match")
        .args(["-f", "%{family} %{style}\\n", "sans-serif"])
        .stdin(Stdio::null())
        .output();
    match output {
        Ok(completed) if completed.status.success() => {
            Value::String(String::from_utf8_lossy(&completed.stdout).trim().to_owned())
        }
        _ => Value::String("unavailable".to_owned()),
    }
}

fn os_release() -> String {
    let Ok(root) = Dir::open_ambient_dir("/", ambient_authority()) else {
        return "unavailable".to_owned();
    };
    root.open("etc/os-release").map_or_else(
        |_| "unavailable".to_owned(),
        |mut file| {
            let mut text = String::new();
            match file.read_to_string(&mut text) {
                Ok(_) => text,
                Err(error) => format!("unavailable: {:?}", error.kind()),
            }
        },
    )
}

pub(super) fn write_evidence(evidence: &Value) -> Result<(), String> {
    let path = repository_root().join(EVIDENCE_PATH);
    let parent = path
        .parent()
        .ok_or_else(|| format!("{path} has no parent directory"))?;
    Dir::create_ambient_dir_all(parent, ambient_authority())
        .map_err(|error| format!("cannot create {parent}: {error}"))?;
    let dir = Dir::open_ambient_dir(parent, ambient_authority())
        .map_err(|error| format!("cannot open {parent}: {error}"))?;
    let text = serde_json::to_string_pretty(evidence)
        .map_err(|error| format!("cannot encode the evidence: {error}"))?;
    dir.write("evidence.json", format!("{text}\n"))
        .map_err(|error| format!("cannot write {path}: {error}"))
}
