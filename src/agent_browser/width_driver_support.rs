//! Shared test seams for the adapter test modules.
//!
//! These helpers classify a process spec by stage and provide injectable
//! process-table, clock, and command-shape utilities used across the
//! cancellation, ownership, and verdict tests.

use std::{
    collections::VecDeque,
    sync::{Arc, Mutex, mpsc},
    time::{Duration, Instant},
};

use super::fake::{FakeRunner, Mode, Recorded};
use crate::{
    agent_browser::{
        CaseRun,
        ownership::{CaseOwnership, OwnershipScan, ProcessTable},
        process::{ProcessFailure, ProcessOutput, ProcessRunner, ProcessSpec, SystemRunner},
        render_case_result,
        trace::Clock,
    },
    case::{CaseResult, MeasurementFailure},
};

/// The stage a fake invocation represents, keyed by its command shape.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum FakeStage {
    Setup,
    Readiness,
    Probe,
    Close,
}

impl FakeStage {
    pub(super) const fn name(self) -> &'static str {
        match self {
            Self::Setup => "setup",
            Self::Readiness => "readiness",
            Self::Probe => "probe",
            Self::Close => "close",
        }
    }

    /// The global command index of the stage's first row in the original
    /// single-batch numbering, so fault indices stay stable across staging.
    pub(super) const fn base(self) -> usize {
        match self {
            Self::Setup | Self::Close => 0,
            Self::Readiness => 3,
            Self::Probe => 4,
        }
    }

    pub(super) fn classify(spec: &ProcessSpec) -> Self {
        if spec
            .arguments
            .iter()
            .any(|argument| argument == std::ffi::OsStr::new("close"))
        {
            return Self::Close;
        }
        let commands: Vec<Vec<String>> = serde_json::from_slice(&spec.stdin).unwrap_or_default();
        match commands
            .first()
            .and_then(|command| command.first())
            .map(String::as_str)
        {
            Some("open") => Self::Setup,
            Some("wait") => Self::Readiness,
            _ => Self::Probe,
        }
    }
}

/// Classifies a process spec into its bounded stage name.
pub(super) fn stage_of(spec: &ProcessSpec) -> &'static str { FakeStage::classify(spec).name() }

/// A close gate installed in the scripted runner for one event.
pub(super) struct CloseGate {
    pub(super) reached: mpsc::Sender<()>,
    pub(super) release: mpsc::Receiver<()>,
}

/// A runner that delegates to a well-formed fake and can gate one close.
pub(super) struct ScriptedRunner {
    inner: Arc<FakeRunner>,
    close_gate: Mutex<Option<CloseGate>>,
}

impl ScriptedRunner {
    pub(super) fn new() -> Arc<Self> {
        Arc::new(Self {
            inner: FakeRunner::new(Mode::WellFormed(super::well_formed())),
            close_gate: Mutex::new(None),
        })
    }

    pub(super) fn install_close_gate(&self, gate: Option<CloseGate>) {
        if let Ok(mut slot) = self.close_gate.lock() {
            *slot = gate;
        }
    }
}

impl ScriptedRunner {
    fn release_close_gate(&self) -> Result<(), MeasurementFailure> {
        let gate_slot = self.close_gate.lock().ok().and_then(|mut slot| slot.take());
        let Some(gate) = gate_slot else {
            return Ok(());
        };
        let _ = gate.reached.send(()).ok();
        match gate.release.recv_timeout(Duration::from_secs(5)) {
            Ok(()) => Ok(()),
            Err(_) => Err(MeasurementFailure::Transport(
                "the scripted close gate was not released".to_owned(),
            )),
        }
    }
}

impl ProcessRunner for ScriptedRunner {
    fn run(&self, spec: &ProcessSpec) -> Result<ProcessOutput, MeasurementFailure> {
        if stage_of(spec) == "close" {
            self.release_close_gate()?;
        }
        self.inner.run(spec)
    }
}

/// The process-table behaviour scripted for one event.
#[derive(Default)]
pub(super) struct TableScript {
    pub(super) scans: VecDeque<Result<OwnershipScan, String>>,
    pub(super) termination_error: bool,
}

impl TableScript {
    pub(super) fn new(scans: Vec<Result<OwnershipScan, String>>, termination_error: bool) -> Self {
        Self {
            scans: VecDeque::from(scans),
            termination_error,
        }
    }
}

/// A process table whose scans and termination result are scripted per event.
pub(super) struct ScriptedTable {
    script: Mutex<TableScript>,
}

impl ScriptedTable {
    pub(super) fn new() -> Arc<Self> {
        Arc::new(Self {
            script: Mutex::new(TableScript::default()),
        })
    }

    pub(super) fn install(&self, script: TableScript) {
        if let Ok(mut current) = self.script.lock() {
            *current = script;
        }
    }
}

impl ProcessTable for ScriptedTable {
    fn scan(&self, _ownership: &CaseOwnership) -> Result<OwnershipScan, String> {
        self.script
            .lock()
            .map_err(|_| "the scripted table lock is poisoned".to_owned())?
            .scans
            .pop_front()
            .unwrap_or_else(|| Ok(OwnershipScan::default()))
    }

    fn terminate(&self, _processes: &[u32], _grace: Duration) -> Result<(), String> {
        let script = self
            .script
            .lock()
            .map_err(|_| "the scripted table lock is poisoned".to_owned())?;
        if script.termination_error {
            Err("termination denied".to_owned())
        } else {
            Ok(())
        }
    }
}

/// Releases a live close gate even when an assertion unwinds.
pub(super) struct GateRelease(Option<mpsc::Sender<()>>);

impl GateRelease {
    pub(super) const fn new(sender: mpsc::Sender<()>) -> Self { Self(Some(sender)) }

    pub(super) fn send(&mut self) {
        if let Some(sender) = self.0.take() {
            let _ = sender.send(()).ok();
        }
    }
}

impl Drop for GateRelease {
    fn drop(&mut self) { self.send(); }
}

pub(super) struct FakeProcessTable {
    scans: Mutex<Vec<Result<OwnershipScan, String>>>,
    terminated: Mutex<Vec<(Vec<u32>, Duration)>>,
    termination_error: Option<String>,
}

impl FakeProcessTable {
    pub(super) fn new(scans: Vec<Result<OwnershipScan, String>>) -> Self {
        Self {
            scans: Mutex::new(scans),
            terminated: Mutex::new(Vec::new()),
            termination_error: None,
        }
    }

    pub(super) fn failing_termination(scans: Vec<Result<OwnershipScan, String>>) -> Self {
        Self {
            scans: Mutex::new(scans),
            terminated: Mutex::new(Vec::new()),
            termination_error: Some("termination denied".to_owned()),
        }
    }

    pub(super) fn owned(pids: Vec<u32>) -> OwnershipScan {
        OwnershipScan {
            owned: pids,
            unverified: Vec::new(),
        }
    }

    pub(super) fn terminated(&self) -> Vec<(Vec<u32>, Duration)> {
        self.terminated
            .lock()
            .map_or_else(|_| Vec::new(), |terminated| terminated.clone())
    }
}

impl ProcessTable for FakeProcessTable {
    fn scan(&self, _ownership: &CaseOwnership) -> Result<OwnershipScan, String> {
        self.scans.lock().map_or_else(
            |_| Err("the fake scan lock is poisoned".to_owned()),
            |mut scans| {
                if scans.is_empty() {
                    Ok(OwnershipScan::default())
                } else {
                    scans.remove(0)
                }
            },
        )
    }

    fn terminate(&self, processes: &[u32], grace: Duration) -> Result<(), String> {
        if let Ok(mut terminated) = self.terminated.lock() {
            terminated.push((processes.to_vec(), grace));
        }
        self.termination_error
            .as_ref()
            .map_or(Ok(()), |error| Err(error.clone()))
    }
}

/// A process table whose survivor scan owns one process, records every scan
/// deadline, rejects expired deadlines, and blocks termination until released.
pub(super) struct GatedTerminationTable {
    scans: Mutex<VecDeque<OwnershipScan>>,
    deadlines: Mutex<Vec<Option<Instant>>>,
    reached: mpsc::Sender<()>,
    release: Mutex<mpsc::Receiver<()>>,
}

impl GatedTerminationTable {
    pub(super) fn new(
        scans: Vec<OwnershipScan>,
        reached: mpsc::Sender<()>,
        release: mpsc::Receiver<()>,
    ) -> Self {
        Self {
            scans: Mutex::new(VecDeque::from(scans)),
            deadlines: Mutex::new(Vec::new()),
            reached,
            release: Mutex::new(release),
        }
    }

    pub(super) fn deadlines(&self) -> Vec<Option<Instant>> {
        self.deadlines
            .lock()
            .map_or_else(|_| Vec::new(), |deadlines| deadlines.clone())
    }
}

impl ProcessTable for GatedTerminationTable {
    fn scan(&self, _ownership: &CaseOwnership) -> Result<OwnershipScan, String> {
        self.scans.lock().map_or_else(
            |_| Err("the termination scan lock is poisoned".to_owned()),
            |mut scans| Ok(scans.pop_front().unwrap_or_default()),
        )
    }

    fn scan_before(
        &self,
        ownership: &CaseOwnership,
        deadline: Option<Instant>,
        clock: &dyn Clock,
    ) -> Result<OwnershipScan, String> {
        if let Ok(mut deadlines) = self.deadlines.lock() {
            deadlines.push(deadline);
        }
        if deadline.is_some_and(|limit| clock.now() >= limit) {
            return Err("the process scan reached its deadline".to_owned());
        }
        self.scan(ownership)
    }

    fn terminate(&self, _processes: &[u32], _grace: Duration) -> Result<(), String> {
        let _ = self.reached.send(()).ok();
        let receiver = self
            .release
            .lock()
            .map_err(|_| "the termination gate lock is poisoned".to_owned())?;
        match receiver.recv_timeout(Duration::from_secs(30)) {
            Ok(()) | Err(mpsc::RecvTimeoutError::Disconnected) => Ok(()),
            Err(mpsc::RecvTimeoutError::Timeout) => {
                Err("the termination gate was not released".to_owned())
            }
        }
    }
}

/// A real process runner that pauses the first stage after its budget was
/// calculated, before the runner resolves the launch deadline.
pub(super) struct GatedSystemRunner {
    pub(super) inner: SystemRunner,
    pub(super) reached: mpsc::Sender<()>,
    pub(super) release: Mutex<Option<mpsc::Receiver<()>>>,
}

impl ProcessRunner for GatedSystemRunner {
    fn run(&self, spec: &ProcessSpec) -> Result<ProcessOutput, MeasurementFailure> {
        self.inner.run(spec)
    }

    fn run_observed(&self, spec: &ProcessSpec) -> Result<ProcessOutput, ProcessFailure> {
        if let Some(receiver) = self.release.lock().ok().and_then(|mut slot| slot.take()) {
            self.reached
                .send(())
                .expect("the launch gate must signal that the stage reached it");
            receiver
                .recv_timeout(Duration::from_secs(5))
                .expect("the launch gate must be released within the bound");
        }
        self.inner.run_observed(spec)
    }
}

pub(super) fn assert_command_shape(record: &Recorded) {
    for expected in ["--no-auto-connect", "--session", "--namespace"] {
        assert!(
            record.arguments.iter().any(|argument| argument == expected),
            "the adapter must pass {expected}: {:?}",
            record.arguments
        );
    }
    assert!(
        record.arguments.iter().any(|argument| argument == "--json")
            && record.arguments.iter().any(|argument| argument == "--bail"),
        "the adapter must request a failing JSON batch: {:?}",
        record.arguments
    );
}

pub(super) fn commands(record: &Recorded) -> Vec<Vec<String>> {
    serde_json::from_slice(&record.stdin).expect("the batch request should be JSON")
}

impl CaseRun {
    pub(crate) fn wait_until_result(&self, budget: Duration) -> CaseResult {
        render_case_result(self, &self.wait_until(budget).into_outcome())
    }

    pub(crate) fn wait_completed_result(&self) -> CaseResult {
        render_case_result(self, &self.wait_completed())
    }

    pub(crate) fn cancellation_report(&self) -> Option<CaseResult> {
        self.cancellation_outcome()
            .map(|outcome| render_case_result(self, &outcome))
    }
}
