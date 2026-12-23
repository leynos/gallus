//! Adapter tests with an injected process runner.
//!
//! The fake runner synthesises protocol rows from the commands the adapter
//! sends, so command order, selector placement, and URL placement are exercised
//! through the real parser. Raw, error, and blocking modes cover malformed,
//! oversized, timed-out, transport, cleanup, and concurrent cases.

#[path = "width_driver_cancel.rs"]
mod cancel;
#[path = "width_driver_cancel_ownership.rs"]
mod cancel_ownership;
#[path = "width_driver_cancel_probe.rs"]
mod cancel_probe;
#[path = "width_driver_directories.rs"]
mod directory_tests;
#[path = "width_driver_errors.rs"]
mod errors;
#[path = "width_driver_fake.rs"]
mod fake;
#[path = "width_driver_fixture.rs"]
mod fixture;
#[path = "width_driver_guard.rs"]
mod guard;
#[path = "width_driver_lease.rs"]
mod lease_tests;
#[path = "width_driver_live.rs"]
mod live;
#[path = "width_driver_live_cancel.rs"]
mod live_cancel;
#[path = "width_driver_live_cli.rs"]
mod live_cli;
#[path = "width_driver_ownership.rs"]
mod ownership_tests;
#[path = "width_driver_process.rs"]
mod process_tests;
#[path = "width_driver_support.rs"]
mod support;
#[path = "width_driver_table.rs"]
mod table_tests;

use std::sync::Arc;

use fake::{FakeRunner, Mode, WellFormed};
use fixture::{adapter, is_empty, measure};
use rstest::rstest;
use tempfile::TempDir;

use super::{
    AgentBrowserAdapter,
    AgentBrowserConfig,
    process::{ProcessOutput, ProcessRunner, ProcessSpec},
};
use crate::case::{BatchOutcome, CaseReason, CaseStatus, MeasurementFailure};

fn well_formed() -> WellFormed { WellFormed::central() }

fn run_mode(mode: Mode) -> crate::case::CaseResult {
    let root = TempDir::new().expect("the scratch root should exist");
    let runner = FakeRunner::new(mode);
    let adapter = adapter(runner, &root);
    let result = measure(&adapter);
    assert!(
        is_empty(root.path()),
        "every case must remove its owned scratch directory"
    );
    result
}

fn run(settings: WellFormed) -> crate::case::CaseResult { run_mode(Mode::WellFormed(settings)) }

#[test]
fn a_successful_case_measures_the_control_fixture() {
    let root = TempDir::new().expect("the scratch root should exist");
    let runner = FakeRunner::new(Mode::WellFormed(well_formed()));
    let adapter = adapter(Arc::clone(&runner), &root);
    let result = measure(&adapter);
    assert_eq!(
        result.status(),
        CaseStatus::Passed,
        "the 720 fixture should pass at the central range"
    );
    assert_eq!(result.measured(), Some(720), "the measured width");
    let records = runner.records();
    assert_eq!(
        records.len(),
        4,
        "one setup, readiness, probe, and close invocation are expected"
    );
    let setup = records.first().expect("the setup record should exist");
    let readiness = records.get(1).expect("the readiness record should exist");
    let probe = records.get(2).expect("the probe record should exist");
    for record in [setup, readiness, probe] {
        assert_command_shape(record);
    }
    assert_eq!(
        commands(setup).get(2).cloned(),
        Some(vec![
            "navigate".to_owned(),
            "http://127.0.0.1:8000/control.html".to_owned()
        ]),
        "the URL must travel as an argument, not inside a script"
    );
    assert_eq!(
        commands(readiness)
            .first()
            .and_then(|row| row.first())
            .cloned(),
        Some("wait".to_owned()),
        "the readiness stage must run a single wait command"
    );
    assert_eq!(
        commands(probe).get(1).cloned(),
        Some(vec![
            "get".to_owned(),
            "count".to_owned(),
            "#checkout".to_owned()
        ]),
        "the selector must travel as an argument"
    );
    assert!(
        records
            .get(3)
            .is_some_and(|record| record.arguments.iter().any(|argument| argument == "close")),
        "the adapter must close its owned session"
    );
    assert!(
        is_empty(root.path()),
        "the owned scratch directory must be removed"
    );
}

use support::{assert_command_shape, commands};

#[test]
fn a_seeded_width_fails_by_one() {
    let mut settings = well_formed();
    settings.width = 721;
    let result = run(settings);
    assert_eq!(
        result.status(),
        CaseStatus::Failed,
        "the 721 fixture must fail"
    );
    assert_eq!(
        result.reason(),
        &CaseReason::AboveUpper { excess: 1 },
        "the seeded failure must be one pixel above the upper bound"
    );
}

#[test]
fn a_missing_marker_is_a_readiness_error() {
    let mut settings = well_formed();
    settings.fail_at = Some(3);
    let result = run(settings);
    assert_eq!(
        result.status(),
        CaseStatus::Error,
        "a readiness timeout is an error"
    );
    assert_eq!(
        result.reason().name(),
        "readiness",
        "the readiness reason must be retained"
    );
    assert_eq!(
        result.evidence().map(|evidence| evidence.batch),
        Some(BatchOutcome::Failed),
        "the failed batch outcome must survive the readiness failure"
    );
}

#[test]
fn a_protocol_failure_retains_the_failed_batch_outcome() {
    let result = run_mode(Mode::Raw {
        stdout: b"not a protocol frame".to_vec(),
        status: Some(7),
        truncated: false,
    });
    assert_eq!(
        result.status(),
        CaseStatus::Error,
        "a malformed batch response is a protocol error"
    );
    assert_eq!(
        result.reason().name(),
        "protocol",
        "the malformed response must be reported as protocol"
    );
    assert_eq!(
        result.evidence().map(|evidence| evidence.batch),
        Some(BatchOutcome::Failed),
        "the failed batch outcome must survive the protocol failure"
    );
}

#[test]
fn a_missing_batch_exit_is_unobserved_in_the_evidence() {
    let result = run_mode(Mode::Raw {
        stdout: b"not a protocol frame".to_vec(),
        status: None,
        truncated: false,
    });
    assert_eq!(
        result.status(),
        CaseStatus::Error,
        "a malformed batch response is a protocol error"
    );
    assert_eq!(
        result.reason().name(),
        "protocol",
        "the malformed response must be reported as protocol"
    );
    let evidence = result
        .evidence()
        .expect("a started batch must carry session evidence");
    assert_eq!(
        evidence.batch,
        BatchOutcome::Unobserved,
        "an unobserved exit code must be recorded as unobserved"
    );
}

#[test]
fn an_absent_object_is_a_failure() {
    let mut settings = well_formed();
    settings.count = 0;
    settings.fail_at = Some(6);
    let result = run(settings);
    assert_eq!(
        result.status(),
        CaseStatus::Failed,
        "an absent object is a measured failure"
    );
    assert_eq!(result.reason().name(), "absent", "the absent reason");
}

#[test]
fn a_zero_count_with_visible_evidence_and_a_failed_box_is_unstable() {
    let mut settings = well_formed();
    settings.count = 0;
    settings.visible = true;
    settings.fail_at = Some(7);
    let result = run(settings);
    assert_eq!(
        result.status(),
        CaseStatus::Inconclusive,
        "positive visibility cannot be reported as absence"
    );
    assert_eq!(
        result.reason().name(),
        "unstable",
        "the zero-count conflict with visibility must be unstable"
    );
}

#[test]
fn a_zero_count_with_a_successful_box_and_a_failed_second_box_is_unstable() {
    let mut settings = well_formed();
    settings.count = 0;
    settings.visible = false;
    settings.fail_at = Some(9);
    let result = run(settings);
    assert_eq!(
        result.status(),
        CaseStatus::Inconclusive,
        "a successful box probe cannot be reported as absence"
    );
    assert_eq!(
        result.reason().name(),
        "unstable",
        "the zero-count conflict with a successful box probe must be unstable"
    );
}

#[test]
fn a_zero_count_with_hidden_evidence_and_a_failed_box_stays_absent() {
    let mut settings = well_formed();
    settings.count = 0;
    settings.visible = false;
    settings.fail_at = Some(7);
    let result = run(settings);
    assert_eq!(
        result.status(),
        CaseStatus::Failed,
        "a zero count with no positive object evidence supports absence"
    );
    assert_eq!(
        result.reason().name(),
        "absent",
        "the absence reason must be preserved"
    );
}

#[test]
fn an_ambiguous_selection_is_inconclusive() {
    let mut settings = well_formed();
    settings.count = 2;
    let result = run(settings);
    assert_eq!(
        result.status(),
        CaseStatus::Inconclusive,
        "two matches cannot witness one object"
    );
}

#[rstest]
#[case(vec![1280, 800, 2, 0, 0, 1280, 800], "a mismatched device pixel ratio cannot pass")]
#[case(vec![1279, 800, 1, 0, 0, 1279, 800], "a mismatched layout width cannot pass")]
#[case(
    vec![1280, 800, 1, 3, 0, 1280, 800],
    "a scrolled page is not the requested measurement epoch"
)]
fn a_viewport_mismatch_cannot_pass(#[case] viewport: Vec<u64>, #[case] diagnostic: &str) {
    let mut settings = well_formed();
    settings.viewport = viewport;
    let result = run(settings);
    assert_eq!(result.status(), CaseStatus::Inconclusive, "{diagnostic}");
    assert_eq!(
        result.reason().name(),
        "viewport_mismatch",
        "a viewport or scroll mismatch must be named for the caller"
    );
}

#[test]
fn unstable_geometry_is_inconclusive() {
    let mut settings = well_formed();
    settings.second_width = Some(721);
    let result = run(settings);
    assert_eq!(
        result.status(),
        CaseStatus::Inconclusive,
        "geometry that changes between frames cannot witness a verdict"
    );
    assert_eq!(
        result.reason().name(),
        "unstable_geometry",
        "the instability must be named"
    );
}

#[rstest]
#[case(true)]
#[case(false)]
fn a_zero_count_with_successful_probes_is_not_absence(#[case] visible: bool) {
    let mut settings = well_formed();
    settings.count = 0;
    settings.visible = visible;
    let result = run(settings);
    assert_eq!(
        result.status(),
        CaseStatus::Inconclusive,
        "a zero count with completed probes is inconsistent evidence"
    );
    assert_eq!(
        result.reason().name(),
        "unstable",
        "the zero-count inconsistency must not be reported as absence"
    );
}

#[test]
fn a_viewport_changing_during_the_pass_is_inconclusive() {
    let mut settings = well_formed();
    settings.viewport_after = Some(vec![1280, 800, 2, 0, 0, 1280, 800]);
    let result = run(settings);
    assert_eq!(
        result.status(),
        CaseStatus::Inconclusive,
        "a changing epoch cannot witness a verdict"
    );
}

#[test]
fn fractional_geometry_is_inconclusive() {
    let mut settings = well_formed();
    settings.fractional_width = Some("720.5".to_owned());
    let result = run(settings);
    assert_eq!(
        result.status(),
        CaseStatus::Inconclusive,
        "fractional widths are excluded without rounding"
    );
    assert_eq!(
        result.reason().name(),
        "fractional_width",
        "fractional geometry must be named as such"
    );
}

#[test]
fn the_storage_sentinel_is_recorded() {
    let mut settings = well_formed();
    settings.sentinel = Some("1".to_owned());
    let result = run(settings);
    assert_eq!(
        result.storage_sentinel(),
        Some("1"),
        "the adapter must expose the observed storage sentinel"
    );
}
