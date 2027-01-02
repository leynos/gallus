//! Admission and ownership tests for failed survivor termination.
//!
//! A termination error is reported as a cleanup failure, but ownership is
//! verified by the subsequent rescan: a clean rescan releases process-wide
//! admission, while surviving or unverified processes keep it withheld.

use std::sync::Arc;

use rstest::rstest;
use tempfile::TempDir;

use super::{
    cancel_support::{gated_adapter, measure_on, short_config},
    support::FakeProcessTable,
};
use crate::{
    agent_browser::{
        AgentBrowserAdapter,
        Support,
        admission::{Admission, SharedAdmission},
        fs::SystemDirectoryOps,
        ownership::OwnershipScan,
        process::ProcessRunner,
        trace::SystemClock,
        width_driver::fake::{FakeRunner, Mode},
    },
    case::{CaseResult, CaseStatus},
};

/// Builds an adapter whose process table fails termination with the given
/// canned scans.
fn failing_termination_adapter(
    root: &TempDir,
    scans: Vec<Result<OwnershipScan, String>>,
    admission: Arc<dyn Admission>,
) -> (AgentBrowserAdapter, Arc<FakeProcessTable>) {
    let table = Arc::new(FakeProcessTable::failing_termination(scans));
    let adapter = AgentBrowserAdapter::with_support(
        short_config(root),
        Support {
            runner: FakeRunner::new(Mode::WellFormed(super::well_formed())),
            processes: Arc::clone(&table) as Arc<dyn crate::agent_browser::ownership::ProcessTable>,
            directories: Arc::new(SystemDirectoryOps),
            clock: Arc::new(SystemClock),
            admission,
        },
    );
    (adapter, table)
}

/// Builds a fresh contender adapter sharing the given process-wide admission.
fn contender(root: &TempDir, admission: Arc<dyn Admission>) -> AgentBrowserAdapter {
    gated_adapter(
        FakeRunner::new(Mode::WellFormed(super::well_formed())) as Arc<dyn ProcessRunner>,
        admission,
        short_config(root),
    )
}

/// Asserts the failed case reported the termination error and quarantined its
/// own adapter slot, and returns the measurement for further checks.
fn assert_termination_failure(adapter: &AgentBrowserAdapter) -> CaseResult {
    let failed = measure_on(adapter);
    assert_eq!(
        failed.reason().name(),
        "cleanup",
        "a failed termination must remain a cleanup failure: {failed:?}"
    );
    assert!(
        failed
            .reason()
            .detail()
            .is_some_and(|detail| detail.contains("cannot terminate owned processes")),
        "the failed termination must be reported: {failed:?}"
    );
    let quarantined = measure_on(adapter);
    assert_eq!(
        quarantined.reason().name(),
        "quarantined",
        "a cleanup failure must still quarantine the owning adapter: {quarantined:?}"
    );
    failed
}

#[test]
fn a_termination_error_with_a_clean_rescan_releases_admission() {
    let root = TempDir::new().expect("the scratch root should exist");
    let admission = Arc::new(SharedAdmission::default());
    let (adapter, table) = failing_termination_adapter(
        &root,
        vec![
            Ok(FakeProcessTable::owned(vec![42])),
            Ok(FakeProcessTable::owned(Vec::new())),
        ],
        Arc::clone(&admission) as Arc<dyn Admission>,
    );
    let _failed = assert_termination_failure(&adapter);
    assert_eq!(
        table.terminated().len(),
        1,
        "the termination attempt must be recorded before the clean rescan"
    );
    let next = measure_on(&contender(
        &root,
        Arc::clone(&admission) as Arc<dyn Admission>,
    ));
    assert_eq!(
        next.status(),
        CaseStatus::Passed,
        "a clean rescan must release process-wide admission despite the termination error: \
         {next:?}"
    );
}

#[rstest]
#[case(
    Ok(FakeProcessTable::owned(vec![42])),
    "a surviving owned process"
)]
#[case(
    Ok(OwnershipScan {
        owned: Vec::new(),
        unverified: vec![99],
    }),
    "an unverified process"
)]
fn a_termination_error_without_a_clean_rescan_withholds_admission(
    #[case] rescan: Result<OwnershipScan, String>,
    #[case] description: &str,
) {
    let root = TempDir::new().expect("the scratch root should exist");
    let admission = Arc::new(SharedAdmission::default());
    let (adapter, _table) = failing_termination_adapter(
        &root,
        vec![Ok(FakeProcessTable::owned(vec![42])), rescan],
        Arc::clone(&admission) as Arc<dyn Admission>,
    );
    let _failed = assert_termination_failure(&adapter);
    let busy = measure_on(&contender(
        &root,
        Arc::clone(&admission) as Arc<dyn Admission>,
    ));
    assert_eq!(
        busy.reason().name(),
        "busy",
        "a termination error with {description} must keep process-wide admission withheld: \
         {busy:?}"
    );
}
