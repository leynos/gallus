//! Helpers for the case-orchestration tests.

use crate::{
    case::{
        CaseRequest,
        CaseResult,
        Dpr,
        Measurement,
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

pub(super) const CENTRAL: &str = "@objects\n    checkout css #checkout\n\n= Checkout =\n    \
                                  checkout:\n        width 240 to 720 px\n";

pub(super) struct FakePort {
    outcome: MeasurementOutcome,
}

impl MeasurementPort for FakePort {
    fn measure(&self, _request: &CaseRequest<'_>) -> MeasurementOutcome { self.outcome.clone() }
}

pub(super) fn contract() -> Contract {
    Contract::from_galen(CENTRAL, "galen-core-v1").expect("the central contract should compile")
}

pub(super) fn scenario() -> Scenario {
    Scenario::new(
        Url::new("http://127.0.0.1:8000/control.html").expect("the URL should be admitted"),
        Selector::new("[data-test-ready]").expect("the selector should be admitted"),
        "control",
        "width-v1",
    )
    .expect("the scenario should be admitted")
}

pub(super) fn viewport(dpr: f64) -> Viewport {
    Viewport::new(
        1280,
        800,
        Dpr::new(dpr).expect("the DPR should be admitted"),
    )
    .expect("the viewport should be admitted")
}

pub(super) fn observed(dpr: f64) -> ObservedViewport {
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

pub(super) fn measurement(width: i64, dpr: f64) -> Measurement {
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

pub(super) fn outcome(measurement: Option<Measurement>) -> MeasurementOutcome {
    MeasurementOutcome {
        measurement,
        failure: None,
        cleanup: None,
        evidence: None,
    }
}

pub(super) fn run_with(outcome: MeasurementOutcome, dpr: f64) -> CaseResult {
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

pub(super) fn run(measurement: Measurement) -> CaseResult {
    run_with(outcome(Some(measurement)), 1.0)
}
