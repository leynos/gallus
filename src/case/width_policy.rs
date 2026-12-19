//! Domain policy tests that exercise raw measurement evidence without an
//! adapter. The fake port supplies raw objects and viewports directly, so the
//! evaluator's rejection and admission rules are verified at the domain
//! boundary.

use rstest::rstest;

use super::{
    CaseStatus,
    ObjectMeasurement,
    RawRect,
    width_case_support::{measurement, observed_object, outcome, run, run_with, zero_count},
};

fn raw_rect(width: f64) -> RawRect {
    RawRect {
        left: 0.0,
        top: 0.0,
        width,
        height: 100.0,
    }
}

#[test]
fn a_transformed_object_is_inconclusive() {
    let mut value = measurement(720, 1.0);
    observed_object(&mut value).transform = "matrix(1, 0, 0, 1, 0, 0)".to_owned();
    let result = run(value);
    assert_eq!(
        result.status(),
        CaseStatus::Inconclusive,
        "a transformed object cannot witness a verdict"
    );
    assert_eq!(
        result.reason().name(),
        "capability",
        "the transform must be reported as unavailable geometry"
    );
    assert_eq!(
        result.selection_count(),
        1,
        "a rejected transform must retain the matched selection count"
    );
    assert!(
        result.present(),
        "a rejected transform must retain presence"
    );
    assert!(
        result.displayed(),
        "a rejected transform must retain the displayed state"
    );
}

#[rstest]
#[case(true)]
#[case(false)]
fn a_zero_count_with_completed_probes_is_inconclusive(#[case] displayed: bool) {
    let mut value = measurement(720, 1.0);
    let object = observed_object(&mut value);
    object.selection_count = 0;
    object.displayed = displayed;
    let result = run(value);
    assert_eq!(
        result.status(),
        CaseStatus::Inconclusive,
        "a zero count with successful probes is inconsistent evidence"
    );
    assert_eq!(
        result.reason().name(),
        "unstable",
        "the zero-count inconsistency must not be admitted as absence"
    );
}

#[test]
fn an_unstable_frame_sequence_is_inconclusive() {
    let mut value = measurement(720, 1.0);
    let object = observed_object(&mut value);
    object.after_frames = raw_rect(721.0);
    let result = run(value);
    assert_eq!(
        result.status(),
        CaseStatus::Inconclusive,
        "geometry changing between frames cannot witness a verdict"
    );
    assert_eq!(
        result.reason().name(),
        "unstable_geometry",
        "the frame instability must be named"
    );
    assert_eq!(
        result.selection_count(),
        1,
        "unstable geometry must retain the matched selection count"
    );
    assert!(
        result.present(),
        "unstable geometry must retain object presence"
    );
    assert!(
        result.displayed(),
        "unstable geometry must retain the displayed state"
    );
}

#[test]
fn a_fractional_offset_is_a_capability_failure() {
    let mut value = measurement(720, 1.0);
    let object = observed_object(&mut value);
    object.raw_rect.left = 0.5;
    object.after_frames.left = 0.5;
    let result = run(value);
    assert_eq!(
        result.status(),
        CaseStatus::Inconclusive,
        "fractional geometry is outside the integer profile"
    );
    assert_eq!(
        result.reason().name(),
        "capability",
        "a fractional offset is not attributed to the width"
    );
}

#[test]
fn a_changed_fractional_frame_width_is_unstable_geometry() {
    let mut value = measurement(720, 1.0);
    let object = observed_object(&mut value);
    object.after_frames = raw_rect(720.5);
    let result = run(value);
    assert_eq!(
        result.status(),
        CaseStatus::Inconclusive,
        "geometry changing between frames cannot witness a verdict"
    );
    assert_eq!(
        result.reason().name(),
        "unstable_geometry",
        "a changing fractional width must be reported as unstable geometry"
    );
}

#[test]
fn a_negative_integral_width_is_out_of_domain() {
    let mut value = measurement(720, 1.0);
    let object = observed_object(&mut value);
    object.raw_rect = raw_rect(-1.0);
    object.after_frames = raw_rect(-1.0);
    let result = run(value);
    assert_eq!(
        result.status(),
        CaseStatus::Inconclusive,
        "a negative width is outside the admitted width domain"
    );
    assert_eq!(
        result.reason().name(),
        "width_out_of_domain",
        "a negative integral width must not be reported as fractional"
    );
    assert_eq!(
        result.raw_width(),
        Some(-1.0),
        "the rejected raw width must remain available as evidence"
    );
}

#[test]
fn a_fractional_width_keeps_its_raw_evidence() {
    let mut value = measurement(720, 1.0);
    let object = observed_object(&mut value);
    object.raw_rect = raw_rect(720.5);
    object.after_frames = raw_rect(720.5);
    let result = run(value);
    assert_eq!(
        result.status(),
        CaseStatus::Inconclusive,
        "a fractional width cannot be admitted as an integer measurement"
    );
    assert_eq!(
        result.reason().name(),
        "fractional_width",
        "a fractional width must retain the fractional reason"
    );
    assert_eq!(
        result.raw_width(),
        Some(720.5),
        "the raw subpixel width must be retained"
    );
    assert_eq!(
        result.selection_count(),
        1,
        "a fractional width must retain the matched selection count"
    );
    assert!(
        result.present(),
        "a fractional width must retain object presence"
    );
    assert!(
        result.displayed(),
        "a fractional width must retain the displayed state"
    );
}

#[test]
fn an_inconsistent_zero_count_measurement_is_unstable() {
    let mut value = measurement(720, 1.0);
    value.object = ObjectMeasurement::ZeroCount(zero_count(0, Some(true), false));
    let result = run(value);
    assert_eq!(
        result.status(),
        CaseStatus::Inconclusive,
        "conflicting zero-count evidence cannot witness a verdict"
    );
    assert_eq!(
        result.reason().name(),
        "unstable",
        "the conflicting zero-count evidence must be named unstable"
    );
}

#[test]
fn a_zero_count_with_a_successful_box_probe_is_unstable_without_visibility() {
    let mut value = measurement(720, 1.0);
    value.object = ObjectMeasurement::ZeroCount(zero_count(0, None, true));
    let result = run(value);
    assert_eq!(
        result.status(),
        CaseStatus::Inconclusive,
        "a successful box probe conflicts with a zero count"
    );
    assert_eq!(
        result.reason().name(),
        "unstable",
        "a box probe with a zero count must be named unstable"
    );
}

#[test]
fn a_zero_count_with_failed_probes_is_absence() {
    let mut value = measurement(720, 1.0);
    value.object = ObjectMeasurement::ZeroCount(zero_count(0, None, false));
    let result = run(value);
    assert_eq!(
        result.status(),
        CaseStatus::Failed,
        "a zero count with no positive object evidence is absence"
    );
    assert_eq!(
        result.reason().name(),
        "absent",
        "absence must keep the absent reason"
    );
}

#[test]
fn a_nonzero_selection_count_in_a_zero_count_probe_is_inconclusive() {
    let mut value = measurement(720, 1.0);
    value.object = ObjectMeasurement::ZeroCount(zero_count(2, Some(false), false));
    let result = run(value);
    assert_eq!(
        result.status(),
        CaseStatus::Inconclusive,
        "a nonzero count in a zero-count probe cannot witness a verdict"
    );
    assert_eq!(
        result.reason().name(),
        "ambiguous_selection",
        "the probe count must be reported as an ambiguous selection"
    );
    assert_eq!(
        result.selection_count(),
        2,
        "the nonzero probe count must be retained on the result"
    );
    assert!(
        result.present(),
        "a nonzero selection count means the object is present"
    );
}

#[test]
fn an_empty_outcome_is_an_invariant_violation() {
    let result = run_with(outcome(None), 1.0);
    assert_eq!(
        result.status(),
        CaseStatus::Error,
        "an outcome with neither evidence nor failure is an evaluator defect"
    );
    assert_eq!(
        result.reason().name(),
        "invariant_violation",
        "the missing outcome must be named as an invariant violation"
    );
}

#[test]
fn a_viewport_change_during_frames_is_unstable() {
    let mut value = measurement(720, 1.0);
    observed_object(&mut value).final_viewport.client_width = 1200;
    let result = run(value);
    assert_eq!(
        result.status(),
        CaseStatus::Inconclusive,
        "a viewport change during the pass cannot witness a verdict"
    );
    assert_eq!(
        result.reason().name(),
        "unstable",
        "the viewport change must be reported as unstable"
    );
}
