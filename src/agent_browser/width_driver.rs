//! Adapter tests with an injected process runner.
//!
//! The fake runner synthesises protocol rows from the commands the adapter
//! sends, so command order, selector placement, and URL placement are exercised
//! through the real parser. Raw, error, and blocking modes cover malformed,
//! oversized, timed-out, transport, cleanup, and concurrent cases.

#[path = "width_driver_errors.rs"]
mod errors;
#[path = "width_driver_fake.rs"]
mod fake;
#[path = "width_driver_process.rs"]
mod process_tests;

use std::sync::{Arc, Barrier};

use fake::{FakeRunner, Mode, Recorded, WellFormed, adapter, is_empty, measure};
use tempfile::TempDir;

use super::{
    AgentBrowserAdapter,
    AgentBrowserConfig,
    process::{ProcessOutput, ProcessRunner, ProcessSpec},
};
use crate::case::{CaseReason, CaseStatus, MeasurementFailure};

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
    assert_eq!(records.len(), 2, "one batch and one close are expected");
    let batch_record = records.first().expect("the batch record should exist");
    assert_command_shape(batch_record);
    assert_eq!(
        commands(batch_record).get(2).cloned(),
        Some(vec![
            "navigate".to_owned(),
            "http://127.0.0.1:8000/control.html".to_owned()
        ]),
        "the URL must travel as an argument, not inside a script"
    );
    assert_eq!(
        commands(batch_record).get(5).cloned(),
        Some(vec![
            "get".to_owned(),
            "count".to_owned(),
            "#checkout".to_owned()
        ]),
        "the selector must travel as an argument"
    );
    assert!(
        records
            .get(1)
            .is_some_and(|record| record.arguments.iter().any(|argument| argument == "close")),
        "the adapter must close its owned session"
    );
    assert!(
        is_empty(root.path()),
        "the owned scratch directory must be removed"
    );
}

fn assert_command_shape(record: &Recorded) {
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

fn commands(record: &Recorded) -> Vec<Vec<String>> {
    serde_json::from_slice(&record.stdin).expect("the batch request should be JSON")
}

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

#[test]
fn a_wrong_dpr_cannot_pass() {
    let mut settings = well_formed();
    settings.viewport = vec![1280, 800, 2, 0, 0, 1280, 800];
    let result = run(settings);
    assert_eq!(
        result.status(),
        CaseStatus::Inconclusive,
        "a mismatched device pixel ratio cannot pass"
    );
}

#[test]
fn a_viewport_mismatch_cannot_pass() {
    let mut settings = well_formed();
    settings.viewport = vec![1279, 800, 1, 0, 0, 1279, 800];
    let result = run(settings);
    assert_eq!(
        result.status(),
        CaseStatus::Inconclusive,
        "a mismatched layout width cannot pass"
    );
}

#[test]
fn a_scrolled_page_cannot_pass() {
    let mut settings = well_formed();
    settings.viewport = vec![1280, 800, 1, 3, 0, 1280, 800];
    let result = run(settings);
    assert_eq!(
        result.status(),
        CaseStatus::Inconclusive,
        "a scrolled page is not the requested measurement epoch"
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
        "unstable",
        "the instability must be named"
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
        "capability",
        "fractional geometry is a capability limit"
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
