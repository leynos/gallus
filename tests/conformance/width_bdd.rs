//! Behavioural scenarios for the width case algebra.
//!
//! The feature file states the acceptance behaviour in Gherkin. Each step uses
//! the production case evaluator with an injected measurement, so the scenarios
//! are a second readable statement of the same result algebra rather than a
//! parallel implementation.

use gallus::{
    case::{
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
    },
    contract::Contract,
};
use googletest::prelude::*;
use pretty_assertions::assert_eq;
use rstest::fixture;
use rstest_bdd_macros::{given, scenario, then, when};

const CENTRAL: &str =
    "@objects\n    checkout css #checkout\n\n= Checkout =\n    checkout:\n        width 240 to \
     720 px\n";

struct FixedPort {
    outcome: MeasurementOutcome,
}

impl MeasurementPort for FixedPort {
    fn measure(&self, _request: &CaseRequest<'_>) -> MeasurementOutcome { self.outcome.clone() }
}

#[derive(Default)]
struct WidthHarness {
    contract: Option<Contract>,
    outcome: Option<MeasurementOutcome>,
    result: Option<CaseResult>,
}

#[fixture]
fn harness() -> WidthHarness {
    // The second statement keeps rstest's macro expansion from tripping
    // rustc's `unused_braces` lint on a single-expression fixture body.
    let harness = WidthHarness::default();
    WidthHarness { ..harness }
}

fn contract(harness: &WidthHarness) -> &Contract {
    harness
        .contract
        .as_ref()
        .expect("the contract step should have compiled the source")
}

fn result(harness: &WidthHarness) -> &CaseResult {
    harness
        .result
        .as_ref()
        .expect("the check step should have produced a result")
}

fn scenario() -> Scenario {
    Scenario::new(
        Url::new("http://127.0.0.1:8000/checkout").expect("the URL is admitted"),
        Selector::new("[data-test-ready]").expect("the selector is admitted"),
        "checkout-empty-v1",
        "width-v1",
    )
    .expect("the scenario is admitted")
}

fn viewport() -> Viewport {
    Viewport::new(1280, 800, Dpr::new(1.0).expect("the DPR is admitted"))
        .expect("the viewport is admitted")
}

fn measurement(width: i64) -> Measurement {
    Measurement {
        observed_viewport: ObservedViewport {
            width: 1280,
            height: 800,
            dpr: 1.0,
            scroll_x: 0.0,
            scroll_y: 0.0,
            client_width: 1280,
            client_height: 800,
            mobile: false,
        },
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
                width: f64::from(u32::try_from(width).expect("the width is non-negative")),
                height: 100.0,
            },
        },
        storage_sentinel: StorageSentinel(None),
        evidence: SessionEvidence {
            session: "gallus-bdd".to_owned(),
            namespace: "gallus-bdd".to_owned(),
            generation: 1,
            batch_exit: Some(0),
        },
    }
}

#[given("a contract that requires a width from 240 to 720 pixels")]
fn compile_contract(harness: &mut WidthHarness) {
    let contract = Contract::from_galen(CENTRAL, "galen-core-v1")
        .expect("the central contract should compile");
    harness.contract = Some(contract);
}

#[given("a displayed browser observation of a 720 pixel checkout")]
fn observed_720(harness: &mut WidthHarness) {
    harness.outcome = Some(MeasurementOutcome {
        measurement: Some(measurement(720)),
        failure: None,
        cleanup: None,
        evidence: None,
    });
}

#[given("a displayed browser observation of a 721 pixel checkout")]
fn observed_721(harness: &mut WidthHarness) {
    harness.outcome = Some(MeasurementOutcome {
        measurement: Some(measurement(721)),
        failure: None,
        cleanup: None,
        evidence: None,
    });
}

#[given("a measurement transport failure")]
fn transport_failure(harness: &mut WidthHarness) {
    harness.outcome = Some(MeasurementOutcome {
        measurement: None,
        failure: Some(MeasurementFailure::Transport("cannot start".to_owned())),
        cleanup: None,
        evidence: None,
    });
}

#[when("the width check runs")]
fn run_check(harness: &mut WidthHarness) {
    let outcome = harness
        .outcome
        .take()
        .expect("an observation step should have prepared the outcome");
    let scenario = scenario();
    let viewport = viewport();
    let request = CaseRequest {
        contract: contract(harness),
        scenario: &scenario,
        viewport,
    };
    harness.result = Some(check(&FixedPort { outcome }, &request));
}

#[then("the result passes with measured width 720 pixels")]
fn result_passes(harness: &WidthHarness) {
    let result = result(harness);
    assert_that!(result.status(), eq(CaseStatus::Passed));
    assert_eq!(result.measured(), Some(720), "the measured width");
}

#[then("the result fails with reason \"above_upper\" and distance 1")]
fn result_fails_by_one(harness: &WidthHarness) {
    let result = result(harness);
    assert_that!(result.status(), eq(CaseStatus::Failed));
    assert_eq!(
        result.reason(),
        &CaseReason::AboveUpper { excess: 1 },
        "the seeded failure must be one pixel above the range"
    );
    insta::assert_snapshot!("width_bdd_seeded", render(result));
}

#[then("the result is an error and cannot pass")]
fn result_is_error(harness: &WidthHarness) {
    let result = result(harness);
    assert_that!(result.status(), eq(CaseStatus::Error));
    assert!(
        matches!(result.reason(), CaseReason::Transport(_)),
        "the transport failure must be retained"
    );
    assert!(!result.is_passed(), "an error can never pass");
}

fn render(result: &CaseResult) -> String {
    format!(
        "status={} reason={} measured={:?}",
        result.status().name(),
        result.reason().name(),
        result.measured()
    )
}

#[scenario(
    path = "tests/features/width.feature",
    name = "The control page passes the inclusive range"
)]
fn control_page_passes(harness: WidthHarness) { let _ = harness; }

#[scenario(
    path = "tests/features/width.feature",
    name = "The seeded page fails one pixel above the range"
)]
fn seeded_page_fails(harness: WidthHarness) { let _ = harness; }

#[scenario(
    path = "tests/features/width.feature",
    name = "A driver failure cannot pass"
)]
fn driver_failure_cannot_pass(harness: WidthHarness) { let _ = harness; }
