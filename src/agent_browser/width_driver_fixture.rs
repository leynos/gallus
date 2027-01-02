//! Shared fixture data and adapter builders for the adapter tests.
//!
//! Keeping the contract, scenario, viewport, and directory helpers in one
//! place keeps each test module focused on the behaviour it exercises.

use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

use tempfile::TempDir;

use super::fake::{CENTRAL, FakeRunner};
use crate::{
    agent_browser::{
        AgentBrowserAdapter,
        AgentBrowserConfig,
        Support,
        admission::OpenAdmission,
        fs::SystemDirectoryOps,
        ownership::SystemProcessTable,
        trace::SystemClock,
    },
    case::{CaseRequest, CaseResult, Dpr, Scenario, Selector, Url, Viewport, check},
    contract::Contract,
};

pub(super) fn adapter(runner: Arc<FakeRunner>, root: &TempDir) -> AgentBrowserAdapter {
    adapter_with_config(
        runner,
        AgentBrowserConfig::new(
            PathBuf::from("/usr/bin/agent-browser"),
            root.path().to_path_buf(),
        ),
    )
}

/// Builds an adapter around a caller-supplied config, for budget tests.
pub(super) fn adapter_with_config(
    runner: Arc<FakeRunner>,
    config: AgentBrowserConfig,
) -> AgentBrowserAdapter {
    AgentBrowserAdapter::with_support(
        config,
        Support {
            runner,
            processes: Arc::new(SystemProcessTable),
            directories: Arc::new(SystemDirectoryOps),
            clock: Arc::new(SystemClock),
            admission: Arc::new(OpenAdmission),
        },
    )
}

pub(super) fn contract() -> Contract {
    Contract::from_galen(CENTRAL, "galen-core-v1").expect("the central contract should compile")
}

pub(super) fn scenario() -> Scenario {
    Scenario::new(
        Url::new("http://127.0.0.1:8000/control.html").expect("the URL is admitted"),
        Selector::new("[data-test-ready]").expect("the selector is admitted"),
        "control",
        "width-v1",
    )
    .expect("the scenario is admitted")
}

pub(super) fn viewport() -> Viewport {
    Viewport::new(1280, 800, Dpr::new(1.0).expect("the DPR is admitted"))
        .expect("the viewport is admitted")
}

pub(super) fn measure(adapter: &AgentBrowserAdapter) -> CaseResult {
    let contract = contract();
    let scenario = scenario();
    let viewport = viewport();
    let request = CaseRequest {
        contract: &contract,
        scenario: &scenario,
        viewport,
    };
    check(adapter, &request)
}

/// Reports whether a directory has no entries.
pub(super) fn is_empty(path: &Path) -> bool {
    let Ok(directory) = cap_std::fs::Dir::open_ambient_dir(path, cap_std::ambient_authority())
    else {
        return false;
    };
    directory
        .entries()
        .is_ok_and(|entries| entries.count() == 0)
}
