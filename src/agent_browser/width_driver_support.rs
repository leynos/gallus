//! Shared test seams for the adapter test modules.
//!
//! These helpers classify a process spec by stage and provide injectable
//! process-table, clock, and command-shape utilities used across the
//! cancellation, ownership, and verdict tests.

use std::{
    collections::VecDeque,
    sync::{Mutex, mpsc},
    time::{Duration, Instant},
};

use super::fake::Recorded;
use crate::agent_browser::{
    ownership::{CaseOwnership, OwnershipScan, ProcessTable},
    process::ProcessSpec,
    trace::Clock,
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

pub(super) struct SteppingClock {
    base: std::time::Instant,
    step: Duration,
    ticks: std::sync::atomic::AtomicU64,
}

impl SteppingClock {
    pub(super) fn new(step: Duration) -> Self { Self::lagging(step, Duration::ZERO) }

    pub(super) fn lagging(step: Duration, lag: Duration) -> Self {
        let now = std::time::Instant::now();
        Self {
            base: now.checked_sub(lag).unwrap_or(now),
            step,
            ticks: std::sync::atomic::AtomicU64::new(0),
        }
    }

    pub(super) fn ticks(&self) -> u64 { self.ticks.load(std::sync::atomic::Ordering::Relaxed) }
}

impl super::super::trace::Clock for SteppingClock {
    fn now(&self) -> std::time::Instant {
        let tick = self
            .ticks
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let saturated = u32::try_from(tick).unwrap_or(u32::MAX);
        self.base + self.step.saturating_mul(saturated)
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
