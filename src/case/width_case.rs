//! Case orchestration tests with an injected measurement port.
//!
//! The fake port supplies valid, absent, hidden, inconclusive, failed, and
//! late-cleanup outcomes. The tests assert observable results: status, reason,
//! distance, measured width, retained subordinate evidence, and the bounded
//! diagnostic rendering used by the Python boundary.

use rstest::rstest;

use super::{
    CaseReason,
    CaseRequest,
    CaseResult,
    CaseStatus,
    Dpr,
    Measurement,
    MeasurementFailure,
    MeasurementOutcome,
    MeasurementPort,
    ObjectMeasurement,
    ObservedViewport,
    RawRect,
    Rect,
    Scenario,
    Selector,
    SessionEvidence,
    StorageSentinel,
    Url,
    Viewport,
    check,
};
use crate::{contract::Contract, width::WidthRange};

const CENTRAL: &str =
    "@objects\n    checkout css #checkout\n\n= Checkout =\n    checkout:\n        width 240 to \
     720 px\n";

struct FakePort {
    outcome: MeasurementOutcome,
}

impl MeasurementPort for FakePort {
    fn measure(&self, _request: &CaseRequest<'_>) -> MeasurementOutcome { self.outcome.clone() }
}

fn contract() -> Contract {
    Contract::from_galen(CENTRAL, "galen-core-v1").expect("the central contract should compile")
}

fn scenario() -> Scenario {
    Scenario::new(
        Url::new("http://127.0.0.1:8000/control.html").expect("the URL should be admitted"),
        Selector::new("[data-test-ready]").expect("the selector should be admitted"),
        "control",
        "width-v1",
    )
    .expect("the scenario should be admitted")
}

fn viewport(dpr: f64) -> Viewport {
    Viewport::new(
        1280,
        800,
        Dpr::new(dpr).expect("the DPR should be admitted"),
    )
    .expect("the viewport should be admitted")
}

fn observed(dpr: f64) -> ObservedViewport {
    ObservedViewport {
        width: 1280,
        height: 800,
        dpr,
        scroll_x: 0.0,
        scroll_y: 0.0,
        client_width: 1280,
        client_height: 800,
        mobile: false,
    }
}

fn measurement(width: i64, dpr: f64) -> Measurement {
    Measurement {
        observed_viewport: observed(dpr),
        object: ObjectMeasurement {
            selection_count: 1,
            present: true,
            displayed: true,
            rect: Rect {
                left: 0,
                top: 0,
                width,
                height: 100,
            },
            raw_rect: RawRect {
                left: 0.0,
                top: 0.0,
                width: f64::from(u32::try_from(width).expect("the test width is non-negative")),
                height: 100.0,
            },
        },
        storage_sentinel: StorageSentinel(None),
        evidence: SessionEvidence {
            session: "gallus-test".to_owned(),
            namespace: "gallus-test".to_owned(),
            generation: 1,
            batch_exit: Some(0),
        },
    }
}

fn outcome(measurement: Option<Measurement>) -> MeasurementOutcome {
    MeasurementOutcome {
        measurement,
        failure: None,
        cleanup: None,
        evidence: None,
    }
}

fn run_with(outcome: MeasurementOutcome, dpr: f64) -> CaseResult {
    let contract = contract();
    let scenario = scenario();
    let viewport = viewport(dpr);
    let request = CaseRequest {
        contract: &contract,
        scenario: &scenario,
        viewport,
    };
    check(&FakePort { outcome }, &request)
}

fn run(measurement: Measurement) -> CaseResult { run_with(outcome(Some(measurement)), 1.0) }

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
