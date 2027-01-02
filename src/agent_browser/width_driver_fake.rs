//! A synthesising process runner for the adapter tests.
//!
//! The runner reads the commands the adapter actually wrote to standard input
//! and answers each one with a protocol-shaped result. A test that changes the
//! command order, a selector, or a URL is therefore exercised through the real
//! parser. Raw and error modes cover responses the synthesis cannot produce.

use std::{
    ffi::OsString,
    sync::{
        Arc,
        Mutex,
        atomic::{AtomicUsize, Ordering},
    },
    time::Duration,
};

use serde_json::{Value, json};

use super::support::FakeStage;
use crate::{
    agent_browser::process::{ProcessOutput, ProcessRunner, ProcessSpec},
    case::MeasurementFailure,
};

pub(super) const CENTRAL: &str = "@objects\n    checkout css #checkout\n\n= Checkout =\n    \
                                  checkout:\n        width 240 to 720 px\n";

/// One recorded process request.
#[derive(Debug, Clone)]
pub(super) struct Recorded {
    pub(super) arguments: Vec<OsString>,
    pub(super) stdin: Vec<u8>,
    /// `None` when the request carried no cancellation token; otherwise
    /// whether that token was already cancelled when the request was built.
    pub(super) cancellation_set: Option<bool>,
}

/// How the runner should answer one batch.
#[derive(Debug, Clone)]
pub(crate) enum Mode {
    WellFormed(WellFormed),
    Raw {
        stdout: Vec<u8>,
        status: Option<i32>,
        truncated: bool,
    },
    Error(MeasurementFailure),
}

/// The synthesis knobs for a well-formed batch.
#[derive(Debug, Clone)]
pub(crate) struct WellFormed {
    pub(super) width: u32,
    pub(super) second_width: Option<u32>,
    pub(super) fractional_width: Option<String>,
    pub(super) viewport: Vec<u64>,
    pub(super) viewport_after: Option<Vec<u64>>,
    /// An optional transform string the fake reports for the object.
    pub(super) transform: Option<String>,
    pub(super) count: u64,
    pub(super) omit_count: bool,
    pub(super) visible: bool,
    pub(super) sentinel: Option<String>,
    pub(super) fail_at: Option<usize>,
    pub(super) exit: Option<i32>,
    /// Error text reported for a failing row.
    pub(super) error_text: Option<String>,
}

impl WellFormed {
    pub(super) fn central() -> Self {
        Self {
            width: 720,
            second_width: None,
            fractional_width: None,
            viewport: vec![1280, 800, 1, 0, 0, 1280, 800],
            viewport_after: None,
            transform: None,
            count: 1,
            omit_count: false,
            visible: true,
            sentinel: None,
            fail_at: None,
            exit: None,
            error_text: None,
        }
    }
}

pub(super) struct FakeRunner {
    mode: Mutex<Mode>,
    records: Mutex<Vec<Recorded>>,
    close_failure: bool,
    batches: AtomicUsize,
    close_delay: std::time::Duration,
}

impl FakeRunner {
    pub(super) fn new(mode: Mode) -> Arc<Self> {
        Arc::new(Self {
            mode: Mutex::new(mode),
            records: Mutex::new(Vec::new()),
            close_failure: false,
            batches: AtomicUsize::new(0),
            close_delay: std::time::Duration::ZERO,
        })
    }

    pub(super) fn with_close_failure(mode: Mode) -> Arc<Self> {
        Arc::new(Self {
            mode: Mutex::new(mode),
            records: Mutex::new(Vec::new()),
            close_failure: true,
            batches: AtomicUsize::new(0),
            close_delay: std::time::Duration::ZERO,
        })
    }

    /// A runner whose `close` blocks for `delay`, to model a timed-out close.
    pub(super) fn with_close_delay(mode: Mode, delay: std::time::Duration) -> Arc<Self> {
        Arc::new(Self {
            mode: Mutex::new(mode),
            records: Mutex::new(Vec::new()),
            close_failure: false,
            batches: AtomicUsize::new(0),
            close_delay: delay,
        })
    }

    pub(super) fn records(&self) -> Vec<Recorded> {
        self.records
            .lock()
            .map_or_else(|_| Vec::new(), |records| records.clone())
    }

    pub(super) fn batches(&self) -> usize { self.batches.load(Ordering::Relaxed) }
}

impl ProcessRunner for FakeRunner {
    fn run(&self, spec: &ProcessSpec) -> Result<ProcessOutput, MeasurementFailure> {
        if let Ok(mut records) = self.records.lock() {
            records.push(Recorded {
                arguments: spec.arguments.clone(),
                stdin: spec.stdin.clone(),
                cancellation_set: spec
                    .cancellation
                    .as_ref()
                    .map(crate::case::CancellationToken::is_cancelled),
            });
        }
        let stage = FakeStage::classify(spec);
        if stage == FakeStage::Close {
            // A real runner blocks up to the deadline; sleep bounded by the
            // requested deadline plus a small margin so a test that models a
            // timed-out close does not outlive the case budget indefinitely.
            if !self.close_delay.is_zero() {
                let remaining = spec.deadline.remaining_at(std::time::Instant::now());
                std::thread::sleep(self.close_delay.min(remaining + Duration::from_secs(1)));
            }
            return Ok(ProcessOutput {
                status: Some(i32::from(self.close_failure)),
                stdout: Vec::new(),
                is_truncated: false,
            });
        }
        if stage == FakeStage::Setup {
            self.batches.fetch_add(1, Ordering::Relaxed);
        }
        let mode =
            self.mode.lock().map(|mode| mode.clone()).map_err(|_| {
                MeasurementFailure::Transport("the fake lock is poisoned".to_owned())
            })?;
        match mode {
            Mode::Error(failure) => Err(failure),
            Mode::Raw {
                stdout,
                status,
                truncated,
            } => Ok(ProcessOutput {
                status,
                stdout,
                is_truncated: truncated,
            }),
            Mode::WellFormed(settings) => Ok(synthesise(&spec.stdin, &settings, stage)),
        }
    }
}

fn synthesise(stdin: &[u8], settings: &WellFormed, stage: FakeStage) -> ProcessOutput {
    let commands: Vec<Vec<String>> = serde_json::from_slice(stdin).unwrap_or_default();
    let base = stage.base();
    let mut rows = Vec::new();
    let mut box_reads = 0_u32;
    let mut viewport_reads = 0_u32;
    let mut failed = false;
    for (local, command) in commands.iter().enumerate() {
        let index = base.saturating_add(local);
        if settings.fail_at == Some(index) {
            let text = settings.error_text.as_deref().unwrap_or("command failed");
            rows.push(row(command, false, &Value::Null, Some(text)));
            failed = true;
            break;
        }
        rows.push(row(
            command,
            true,
            &result_for(command, settings, &mut box_reads, &mut viewport_reads),
            None,
        ));
    }
    let status = if failed {
        settings.exit.or(Some(1))
    } else {
        settings.exit.or(Some(0))
    };
    let encoded = serde_json::to_string(&rows).unwrap_or_default();
    let stdout = settings.fractional_width.as_ref().map_or_else(
        || encoded.clone().into_bytes(),
        |token| {
            encoded
                .replace(
                    &format!("\"width\":{}", settings.width),
                    &format!("\"width\":{token}"),
                )
                .into_bytes()
        },
    );
    ProcessOutput {
        status,
        stdout,
        is_truncated: false,
    }
}

fn row(command: &[String], success: bool, result: &Value, error: Option<&str>) -> Value {
    json!({
        "command": command,
        "success": success,
        "result": result,
        "error": error,
    })
}

fn result_for(
    command: &[String],
    settings: &WellFormed,
    box_reads: &mut u32,
    viewport_reads: &mut u32,
) -> Value {
    match command.first().map(String::as_str) {
        Some("open") => json!({"launched": true}),
        Some("set") => json!({"mobile": false, "deviceScaleFactor": 1}),
        Some("navigate" | "wait") => json!({}),
        Some("get") if command.get(1).map(String::as_str) == Some("count") => {
            count_result(settings)
        }
        Some("get") if command.get(1).map(String::as_str) == Some("box") => {
            box_result(settings, box_reads)
        }
        Some("is") => json!({"visible": settings.visible}),
        Some("eval") => eval_result(command, settings, viewport_reads),
        _ => Value::Null,
    }
}

fn count_result(settings: &WellFormed) -> Value {
    if settings.omit_count {
        json!({})
    } else {
        json!({"count": settings.count})
    }
}

fn box_result(settings: &WellFormed, box_reads: &mut u32) -> Value {
    *box_reads = box_reads.saturating_add(1);
    let width = if *box_reads > 1 {
        settings.second_width.unwrap_or(settings.width)
    } else {
        settings.width
    };
    json!({"x": 0, "y": 0, "width": width, "height": 100})
}

fn eval_result(command: &[String], settings: &WellFormed, viewport_reads: &mut u32) -> Value {
    let script = command.get(1).map_or("", String::as_str);
    if script.starts_with("[window.innerWidth") {
        *viewport_reads = viewport_reads.saturating_add(1);
        let values = if *viewport_reads > 1 {
            settings
                .viewport_after
                .clone()
                .unwrap_or_else(|| settings.viewport.clone())
        } else {
            settings.viewport.clone()
        };
        json!({"result": values})
    } else if script.starts_with("(async") {
        json!({"result": true})
    } else if script.contains("localStorage") {
        json!({"result": settings.sentinel.clone().map_or(Value::Null, Value::String)})
    } else if script.contains("getComputedStyle") {
        json!({"result": settings.transform.clone().unwrap_or_else(|| "none".to_owned())})
    } else {
        Value::Null
    }
}

pub(super) use super::fixture::{contract, is_empty, measure, scenario, viewport};
