//! Shared seams and assertions for the cancellation test modules.
//!
//! The gated runner, gated directory seam, and fixture helpers keep the
//! cancellation tests focused on prompt return, partial reports, admission
//! retention, and verified cleanup.

use std::{
    path::Path,
    sync::{Arc, Mutex, mpsc},
    time::Duration,
};

use tempfile::TempDir;

use super::fake::FakeRunner;
use crate::{
    agent_browser::{
        AgentBrowserAdapter,
        AgentBrowserConfig,
        Support,
        admission::Admission,
        fs::{DirectoryOps, SystemDirectoryOps},
        process::{ProcessOutput, ProcessRunner, ProcessSpec},
        trace::SystemClock,
    },
    case::{CancellationToken, CaseRequest, CaseResult, MeasurementFailure, OwnedCaseRequest},
};

pub(super) const READINESS: &str = "readiness";
pub(super) const PROBE: &str = "probe";
pub(super) const CLOSE: &str = "close";

/// A gate that blocks one named stage until the test releases it.
pub(super) struct Gate {
    stage: &'static str,
    reached: mpsc::Sender<()>,
    release: Mutex<mpsc::Receiver<()>>,
}

impl Gate {
    pub(super) fn new(stage: &'static str) -> (Arc<Self>, mpsc::Receiver<()>, mpsc::Sender<()>) {
        let (reached_tx, reached_rx) = mpsc::channel();
        let (release_tx, release_rx) = mpsc::channel();
        (
            Arc::new(Self {
                stage,
                reached: reached_tx,
                release: Mutex::new(release_rx),
            }),
            reached_rx,
            release_tx,
        )
    }
}

/// A runner that delegates to a `FakeRunner` but blocks a named stage.
pub(super) struct GatedRunner {
    pub(super) inner: Arc<FakeRunner>,
    pub(super) gate: Arc<Gate>,
}

impl ProcessRunner for GatedRunner {
    fn run(&self, spec: &ProcessSpec) -> Result<ProcessOutput, MeasurementFailure> {
        if super::support::stage_of(spec) == self.gate.stage {
            let _ = self.gate.reached.send(()).ok();
            let receiver = self
                .gate
                .release
                .lock()
                .map_err(|_| MeasurementFailure::Transport("gate lock poisoned".to_owned()))?;
            wait_for_release(spec, &receiver)?;
        }
        self.inner.run(spec)
    }
}

fn wait_for_release(
    spec: &ProcessSpec,
    receiver: &mpsc::Receiver<()>,
) -> Result<(), MeasurementFailure> {
    loop {
        if spec
            .cancellation
            .as_ref()
            .is_some_and(CancellationToken::is_cancelled)
        {
            return Err(MeasurementFailure::Cancelled);
        }
        match receiver.recv_timeout(Duration::from_millis(10)) {
            Ok(()) | Err(mpsc::RecvTimeoutError::Disconnected) => return Ok(()),
            Err(mpsc::RecvTimeoutError::Timeout) => {}
        }
    }
}

/// A directory seam that blocks removals until the test releases the gate.
pub(super) struct GatedDirectories {
    pub(super) reached: mpsc::Sender<()>,
    pub(super) release: Mutex<mpsc::Receiver<()>>,
    pub(super) released: std::sync::atomic::AtomicBool,
}

impl GatedDirectories {
    fn wait_once(&self) {
        let is_first = !self
            .released
            .swap(true, std::sync::atomic::Ordering::AcqRel);
        if !is_first {
            return;
        }
        if let Ok(receiver) = self.release.lock() {
            let _ = receiver.recv().ok();
        }
    }
}

impl DirectoryOps for GatedDirectories {
    fn remove(&self, root: &Path, name: &str) -> Result<(), String> {
        let _ = self.reached.send(()).ok();
        self.wait_once();
        SystemDirectoryOps.remove(root, name)
    }
}

pub(super) fn owned_request() -> OwnedCaseRequest {
    let contract = crate::agent_browser::width_driver::fake::contract();
    let scenario = crate::agent_browser::width_driver::fake::scenario();
    let viewport = crate::agent_browser::width_driver::fake::viewport();
    OwnedCaseRequest::new(contract, scenario, viewport)
}

pub(super) fn gated_adapter(
    runner: Arc<dyn ProcessRunner>,
    admission: Arc<dyn Admission>,
    config: AgentBrowserConfig,
) -> AgentBrowserAdapter {
    AgentBrowserAdapter::with_support(
        config,
        Support {
            runner,
            processes: Arc::new(super::table_tests::FakeProcessTable::new(Vec::new())),
            directories: Arc::new(SystemDirectoryOps),
            clock: Arc::new(SystemClock),
            admission,
        },
    )
}

pub(super) fn short_config(root: &TempDir) -> AgentBrowserConfig {
    let mut config = AgentBrowserConfig::new(
        std::path::PathBuf::from("/usr/bin/agent-browser"),
        root.path().to_path_buf(),
    );
    config.case_budget = Duration::from_millis(400);
    config.cleanup_budget = Duration::from_millis(150);
    config.readiness_budget = Duration::from_secs(1);
    config
}

pub(super) fn session_of(result: &CaseResult) -> Option<String> {
    result.evidence().map(|evidence| evidence.session.clone())
}

pub(super) fn scenario_request() -> (
    crate::contract::Contract,
    crate::case::Scenario,
    crate::case::Dpr,
) {
    let contract = super::fake::contract();
    let scenario = super::fake::scenario();
    let dpr = crate::case::Dpr::new(1.0).expect("1.0 is admitted");
    (contract, scenario, dpr)
}

/// Measures an adapter through the ordinary port without a `CaseRun` handle.
pub(super) fn measure_on(adapter: &AgentBrowserAdapter) -> CaseResult {
    let (contract, scenario, dpr) = scenario_request();
    let viewport = crate::case::Viewport::new(1280, 800, dpr).expect("the viewport is admitted");
    let request = CaseRequest {
        contract: &contract,
        scenario: &scenario,
        viewport,
    };
    crate::case::check(adapter, &request)
}
