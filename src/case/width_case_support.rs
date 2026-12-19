//! Helpers for the case-orchestration tests.

use crate::{
    case::{
        BatchOutcome,
        CaseRequest,
        CaseResult,
        Dpr,
        Measurement,
        MeasurementOutcome,
        MeasurementPort,
        ObjectMeasurement,
        ObservedObject,
        ObservedViewport,
        RawRect,
        Scenario,
        Selector,
        SessionEvidence,
        StorageSentinel,
        Url,
        Viewport,
        ZeroCountProbe,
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

fn raw_rect(width: f64) -> RawRect {
    RawRect {
        left: 0.0,
        top: 0.0,
        width,
        height: 100.0,
    }
}

pub(super) fn measurement(width: i64, dpr: f64) -> Measurement {
    let raw = raw_rect(f64::from(
        u32::try_from(width).expect("the test width is non-negative"),
    ));
    Measurement {
        observed_viewport: observed(dpr),
        object: ObjectMeasurement::Observed(ObservedObject {
            selection_count: 1,
            displayed: true,
            raw_rect: raw,
            after_frames: raw,
            final_viewport: observed(dpr),
            transform: "none".to_owned(),
        }),
        storage_sentinel: StorageSentinel(None),
        evidence: SessionEvidence {
            session: "gallus-test".to_owned(),
            namespace: "gallus-test".to_owned(),
            generation: 1,
            batch: BatchOutcome::Completed,
        },
    }
}

pub(super) fn observed_object(measurement: &mut Measurement) -> &mut ObservedObject {
    match &mut measurement.object {
        ObjectMeasurement::Observed(object) => object,
        ObjectMeasurement::ZeroCount(_) => {
            panic!("the test measurement should be observed")
        }
    }
}

pub(super) fn zero_count(
    selection_count: u64,
    visibility: Option<bool>,
    has_box_probe: bool,
) -> ZeroCountProbe {
    ZeroCountProbe {
        selection_count,
        visibility,
        box_probe_succeeded: has_box_probe,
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
