//! Case orchestration tests with an injected measurement port.
//!
//! The fake port supplies valid, absent, hidden, inconclusive, failed, and
//! late-cleanup outcomes. The tests assert observable results: status, reason,
//! distance, measured width, retained subordinate evidence, and the bounded
//! diagnostic rendering used by the Python boundary.

use rstest::rstest;

use super::{
    CaseReason,
    CaseResult,
    CaseStatus,
    Dpr,
    MeasurementFailure,
    MeasurementOutcome,
    Scenario,
    Selector,
    Url,
    Viewport,
};
use crate::{contract::Contract, width::WidthRange};

#[path = "width_case_support.rs"]
mod support;

use support::{CENTRAL, measurement, outcome, run, run_with};

#[rstest]
#[case(239, CaseStatus::Failed, "below_lower", Some(1))]
#[case(240, CaseStatus::Passed, "passed", None)]
#[case(720, CaseStatus::Passed, "passed", None)]
#[case(721, CaseStatus::Failed, "above_upper", Some(1))]
fn the_central_witnesses_classify_exactly(
    #[case] width: i64,
    #[case] status: CaseStatus,
    #[case] reason: &str,
    #[case] distance: Option<u32>,
) {
    let result = run(measurement(width, 1.0));
    assert_eq!(
        result.status(),
        status,
        "a {width} pixel measurement should be {status:?}"
    );
    assert_eq!(
        result.reason().name(),
        reason,
        "a {width} pixel measurement should have reason {reason}"
    );
    assert_eq!(
        result.reason().distance(),
        distance,
        "a {width} pixel measurement should report distance {distance:?}"
    );
    assert_eq!(
        result.measured(),
        u32::try_from(width).ok(),
        "the measured width should be retained"
    );
    assert_eq!(result.rule_line(), 6, "the result must carry the rule line");
    assert_eq!(
        result.selection_count(),
        1,
        "the unique selection count must be retained"
    );
    assert!(result.present(), "the object must be present");
    assert!(result.displayed(), "the object must be displayed");
    assert_eq!(
        result.observed_rect().map(|rect| rect.width),
        Some(width),
        "the observed integer rectangle must be retained"
    );
}

#[test]
fn an_absent_object_is_a_failed_measurement() {
    let mut value = measurement(720, 1.0);
    value.object.selection_count = 0;
    value.object.present = false;
    value.object.displayed = false;
    let result = run(value);
    assert_eq!(
        result.status(),
        CaseStatus::Failed,
        "an absent object must fail the predicate"
    );
    assert_eq!(
        result.reason().name(),
        "absent",
        "an absent object must carry the absent reason"
    );
    assert_eq!(result.measured(), None, "absence has no measurement");
}

#[test]
fn a_hidden_object_is_a_failed_measurement() {
    let mut value = measurement(720, 1.0);
    value.object.displayed = false;
    let result = run(value);
    assert_eq!(
        result.status(),
        CaseStatus::Failed,
        "a hidden object must fail the predicate"
    );
    assert_eq!(
        result.reason().name(),
        "not_visible",
        "a hidden object must carry the not-visible reason"
    );
}

#[test]
fn an_ambiguous_selection_is_inconclusive() {
    let mut value = measurement(720, 1.0);
    value.object.selection_count = 2;
    let result = run(value);
    assert_eq!(
        result.status(),
        CaseStatus::Inconclusive,
        "an ambiguous selection cannot witness a verdict"
    );
}

#[test]
fn a_wrong_dpr_cannot_pass() {
    let result = run_with(outcome(Some(measurement(720, 2.0))), 1.0);
    assert_eq!(
        result.status(),
        CaseStatus::Inconclusive,
        "a mismatched device pixel ratio cannot pass"
    );
    assert_eq!(
        result.reason().name(),
        "viewport_mismatch",
        "the mismatch must be named"
    );
}

#[test]
fn a_scrolled_page_cannot_pass() {
    let mut value = measurement(720, 1.0);
    value.observed_viewport.scroll_x = 4.0;
    let result = run(value);
    assert_eq!(
        result.status(),
        CaseStatus::Inconclusive,
        "a scrolled page is not the requested measurement epoch"
    );
}

#[test]
fn a_transport_failure_is_an_error() {
    let outcome = MeasurementOutcome {
        measurement: None,
        failure: Some(MeasurementFailure::Transport("cannot start".to_owned())),
        cleanup: None,
        evidence: None,
    };
    let result = run_with(outcome, 1.0);
    assert_eq!(
        result.status(),
        CaseStatus::Error,
        "a transport failure is an execution error, not a verdict"
    );
    assert_eq!(
        result.reason().name(),
        "transport",
        "the transport reason must be retained"
    );
}

#[test]
fn a_capability_failure_is_inconclusive() {
    let outcome = MeasurementOutcome {
        measurement: None,
        failure: Some(MeasurementFailure::Capability(
            "fractional geometry".to_owned(),
        )),
        cleanup: None,
        evidence: None,
    };
    let result = run_with(outcome, 1.0);
    assert_eq!(
        result.status(),
        CaseStatus::Inconclusive,
        "unavailable geometry is inconclusive"
    );
}

#[test]
fn a_cleanup_failure_preserves_a_confirmed_violation() {
    let outcome = MeasurementOutcome {
        measurement: Some(measurement(721, 1.0)),
        failure: None,
        cleanup: Some(MeasurementFailure::Cleanup("close failed".to_owned())),
        evidence: None,
    };
    let result = run_with(outcome, 1.0);
    assert_eq!(
        result.status(),
        CaseStatus::Error,
        "cleanup failure outranks the verdict"
    );
    assert_eq!(
        result.reason().name(),
        "cleanup",
        "the cleanup failure is primary"
    );
    assert!(
        result
            .subordinate()
            .iter()
            .any(|reason| reason.name() == "above_upper"),
        "the confirmed one-pixel violation must remain subordinate: {:?}",
        result.subordinate()
    );
}

#[test]
fn cleanup_outranks_an_inconclusive_measurement_failure() {
    let outcome = MeasurementOutcome {
        measurement: Some(measurement(720, 1.0)),
        failure: Some(MeasurementFailure::Capability(
            "fractional geometry".to_owned(),
        )),
        cleanup: Some(MeasurementFailure::Cleanup("close failed".to_owned())),
        evidence: None,
    };
    let result = run_with(outcome, 1.0);
    assert_eq!(
        result.status(),
        CaseStatus::Error,
        "cleanup failure must outrank an inconclusive measurement"
    );
    assert_eq!(
        result.reason().name(),
        "cleanup",
        "the cleanup failure must remain primary"
    );
    assert!(
        result
            .subordinate()
            .iter()
            .any(|reason| reason.name() == "capability"),
        "the capability failure must remain subordinate: {:?}",
        result.subordinate()
    );
}

#[test]
fn an_equal_severity_tie_keeps_the_measurement_failure_primary() {
    let outcome = MeasurementOutcome {
        measurement: Some(measurement(720, 1.0)),
        failure: Some(MeasurementFailure::Transport("cannot start".to_owned())),
        cleanup: Some(MeasurementFailure::Cleanup("close failed".to_owned())),
        evidence: None,
    };
    let result = run_with(outcome, 1.0);
    assert_eq!(
        result.status(),
        CaseStatus::Error,
        "two error-class failures keep the run an error"
    );
    assert_eq!(
        result.reason().name(),
        "transport",
        "the measurement failure wins an equal-severity tie"
    );
    assert!(
        result
            .subordinate()
            .iter()
            .any(|reason| reason.name() == "cleanup"),
        "the cleanup failure must remain subordinate: {:?}",
        result.subordinate()
    );
}

#[test]
fn the_contract_rule_span_is_retained() {
    let result = run(measurement(720, 1.0));
    assert_eq!(
        result.rule_span().text(CENTRAL),
        Some("width 240 to 720 px"),
        "the result must carry the exact rule span"
    );
    assert_eq!(
        result.expected(),
        WidthRange::new(
            crate::width::CssPixels::new(240).expect("240 is admitted"),
            crate::width::CssPixels::new(720).expect("720 is admitted")
        )
        .expect("the range is ordered"),
        "the result must carry the expected inclusive range"
    );
}

fn render(result: &CaseResult) -> String {
    format!(
        "status={} reason={} measured={:?} observed={:?} subordinate={:?}",
        result.status().name(),
        result.reason().name(),
        result.measured(),
        result
            .observed_viewport()
            .map(|viewport| (viewport.width, viewport.height, viewport.dpr)),
        result
            .subordinate()
            .iter()
            .map(CaseReason::name)
            .collect::<Vec<_>>()
    )
}

#[test]
fn the_failed_diagnostic_is_stable() {
    let result = run(measurement(721, 1.0));
    insta::assert_snapshot!("width_case_failed", render(&result));
}

#[test]
fn the_cleanup_diagnostic_is_stable() {
    let outcome = MeasurementOutcome {
        measurement: Some(measurement(721, 1.0)),
        failure: None,
        cleanup: Some(MeasurementFailure::Cleanup("close failed".to_owned())),
        evidence: None,
    };
    let result = run_with(outcome, 1.0);
    insta::assert_snapshot!("width_case_cleanup", render(&result));
}

#[test]
fn the_input_constructors_enforce_their_boundaries() {
    assert!(
        Dpr::new(0.0).is_none() && Dpr::new(f64::NAN).is_none() && Dpr::new(8.5).is_none(),
        "only finite ratios in (0, 8] are admitted"
    );
    assert!(
        Viewport::new(0, 800, Dpr::new(1.0).expect("1.0 is admitted")).is_none(),
        "a zero viewport is not admitted"
    );
    assert!(
        Url::new("http://user@example.com/").is_none(),
        "user information is not admitted"
    );
    assert!(
        Url::new("ftp://example.com/").is_none(),
        "only HTTP(S) is admitted"
    );
    assert!(
        Url::new("http://example.com?contact=a@b").is_some(),
        "an @ in the query is not user information"
    );
    assert!(
        Url::new("http://?contact=a@b").is_none(),
        "an empty host is not admitted"
    );
    assert!(
        Contract::from_galen(
            "@objects\n    checkout css #_checkout\n\n= Checkout =\n    checkout:\n        width \
             1 px\n",
            "galen-core-v1"
        )
        .is_ok(),
        "an identifier may start with an underscore"
    );
    assert!(
        Contract::from_galen(
            "@objects\n    checkout css #123\n\n= Checkout =\n    checkout:\n        width 1 px\n",
            "galen-core-v1"
        )
        .is_err(),
        "an unescaped numeric id is not a valid selector"
    );
    assert!(
        Selector::new("bad\u{0}selector").is_none(),
        "control characters are not admitted"
    );
    assert!(
        Scenario::new(
            Url::new("http://example.com/").expect("the URL is admitted"),
            Selector::new("#checkout").expect("the selector is admitted"),
            "",
            "v1"
        )
        .is_none(),
        "an empty fixture id is not admitted"
    );
}
