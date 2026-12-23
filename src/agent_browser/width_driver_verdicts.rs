//! Viewport, geometry, and sentinel verdict tests for the adapter.
//!
//! These cases verify that mismatched viewports, scroll offsets, unstable
//! geometry, fractional widths, and storage sentinels reach the right
//! verdicts through the real parser and evaluator.

use rstest::rstest;

use super::{
    fake::{Mode, WellFormed},
    run_mode,
    well_formed,
};
use crate::case::CaseStatus;

fn run(settings: WellFormed) -> crate::case::CaseResult { run_mode(Mode::WellFormed(settings)) }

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
