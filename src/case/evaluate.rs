//! Pure evaluation of one measurement against one compiled contract.

use super::{
    CaseReason,
    CaseRequest,
    CaseResult,
    CaseStatus,
    Measurement,
    MeasurementFailure,
    MeasurementOutcome,
    MeasurementPort,
    ObservedViewport,
    Scenario,
    ScenarioIdentity,
    SessionEvidence,
    Viewport,
};
use crate::width::{CssPixels, WidthVerdict};

/// Runs one case through the port and the pure evaluator.
#[must_use]
pub fn check(port: &impl MeasurementPort, request: &CaseRequest<'_>) -> CaseResult {
    let outcome = port.measure(request);
    outcome_case(request, &outcome)
}

/// The execution failures that can accompany one measurement.
struct FailureSet {
    primary: Option<(CaseStatus, CaseReason)>,
    measurement: Option<(CaseStatus, CaseReason)>,
    cleanup: Option<(CaseStatus, CaseReason)>,
}

fn outcome_case(request: &CaseRequest<'_>, outcome: &MeasurementOutcome) -> CaseResult {
    let failure = outcome.failure.as_ref().map(failure_status);
    let cleanup = outcome.cleanup.as_ref().map(failure_status);
    let failures = FailureSet {
        primary: choose_primary(failure.clone(), cleanup.clone()),
        measurement: failure,
        cleanup,
    };
    if let Some(measurement) = &outcome.measurement {
        return measured_case(request, measurement, failures);
    }
    let mut result = missing_case(request, failures, outcome.evidence.as_ref());
    // A fractional reading is still typed evidence: surface the raw subpixel
    // width even though no integer measurement could be constructed.
    if let Some(MeasurementFailure::FractionalWidth { raw_bits, .. }) = &outcome.failure {
        result.raw_width = Some(f64::from_bits(*raw_bits));
    }
    result
}

fn measured_case(
    request: &CaseRequest<'_>,
    measurement: &Measurement,
    failures: FailureSet,
) -> CaseResult {
    let base = evaluate(request, measurement);
    let Some((status, primary_reason)) = failures.primary else {
        return base;
    };
    let mut subordinate = vec![base.reason.clone()];
    push_other_reasons(
        &mut subordinate,
        [failures.measurement, failures.cleanup],
        &primary_reason,
    );
    CaseResult {
        status,
        reason: primary_reason,
        subordinate,
        ..base
    }
}

fn missing_case(
    request: &CaseRequest<'_>,
    failures: FailureSet,
    evidence: Option<&SessionEvidence>,
) -> CaseResult {
    let (status, primary_reason) = failures.primary.unwrap_or_else(|| {
        (
            CaseStatus::Error,
            CaseReason::Protocol("no measurement and no failure".to_owned()),
        )
    });
    let mut result = failure_case(request, Some(&primary_reason), evidence);
    result.status = status;
    push_other_reasons(
        &mut result.subordinate,
        [failures.measurement, failures.cleanup],
        &primary_reason,
    );
    result
}

fn push_other_reasons(
    subordinate: &mut Vec<CaseReason>,
    candidates: [Option<(CaseStatus, CaseReason)>; 2],
    primary_reason: &CaseReason,
) {
    for other in candidates.into_iter().flatten() {
        if other.1 != *primary_reason {
            subordinate.push(other.1);
        }
    }
}

fn choose_primary(
    left: Option<(CaseStatus, CaseReason)>,
    right: Option<(CaseStatus, CaseReason)>,
) -> Option<(CaseStatus, CaseReason)> {
    match (left, right) {
        (None, other) | (other, None) => other,
        (Some((left_status, left_reason)), Some((right_status, right_reason))) => {
            if severity(right_status) > severity(left_status) {
                Some((right_status, right_reason))
            } else {
                Some((left_status, left_reason))
            }
        }
    }
}

const fn severity(status: CaseStatus) -> u8 {
    match status {
        CaseStatus::Passed => 0,
        CaseStatus::Failed => 1,
        CaseStatus::Inconclusive => 2,
        CaseStatus::Error => 3,
    }
}

fn failure_case(
    request: &CaseRequest<'_>,
    reason: Option<&CaseReason>,
    evidence: Option<&SessionEvidence>,
) -> CaseResult {
    let (status, primary_reason) = reason.map_or_else(
        || {
            (
                CaseStatus::Error,
                CaseReason::Protocol("no measurement and no failure".to_owned()),
            )
        },
        |given_reason| {
            let status = match given_reason {
                CaseReason::Busy
                | CaseReason::Quarantined(_)
                | CaseReason::Unavailable(_)
                | CaseReason::Transport(_)
                | CaseReason::Timeout(_)
                | CaseReason::Protocol(_)
                | CaseReason::Readiness(_)
                | CaseReason::Cleanup(_) => CaseStatus::Error,
                CaseReason::ViewportMismatch(_)
                | CaseReason::UnstableGeometry
                | CaseReason::FractionalWidth(_)
                | CaseReason::WidthOutOfDomain(_)
                | CaseReason::EvidenceMismatch(_)
                | CaseReason::Unstable(_)
                | CaseReason::Capability(_)
                | CaseReason::Selection { .. } => CaseStatus::Inconclusive,
                CaseReason::BelowLower { .. }
                | CaseReason::AboveUpper { .. }
                | CaseReason::Absent
                | CaseReason::NotVisible => CaseStatus::Failed,
                CaseReason::Passed => CaseStatus::Passed,
            };
            (status, given_reason.clone())
        },
    );
    base_result(request, status, primary_reason, evidence)
}

fn failure_status(failure: &MeasurementFailure) -> (CaseStatus, CaseReason) {
    match failure {
        MeasurementFailure::Busy => (CaseStatus::Error, CaseReason::Busy),
        MeasurementFailure::Quarantined(detail) => {
            (CaseStatus::Error, CaseReason::Quarantined(detail.clone()))
        }
        MeasurementFailure::Unavailable(detail) => {
            (CaseStatus::Error, CaseReason::Unavailable(detail.clone()))
        }
        MeasurementFailure::Transport(detail) => {
            (CaseStatus::Error, CaseReason::Transport(detail.clone()))
        }
        MeasurementFailure::Timeout { phase } => {
            (CaseStatus::Error, CaseReason::Timeout(phase.clone()))
        }
        MeasurementFailure::Protocol(detail) => {
            (CaseStatus::Error, CaseReason::Protocol(detail.clone()))
        }
        MeasurementFailure::Readiness(detail) => {
            (CaseStatus::Error, CaseReason::Readiness(detail.clone()))
        }
        MeasurementFailure::Cleanup(detail) => {
            (CaseStatus::Error, CaseReason::Cleanup(detail.clone()))
        }
        MeasurementFailure::Unstable(detail) => (
            CaseStatus::Inconclusive,
            CaseReason::Unstable(detail.clone()),
        ),
        MeasurementFailure::Capability(detail) => (
            CaseStatus::Inconclusive,
            CaseReason::Capability(detail.clone()),
        ),
        MeasurementFailure::FractionalWidth { raw_bits, detail } => (
            CaseStatus::Inconclusive,
            CaseReason::FractionalWidth(format!("{} ({detail})", f64::from_bits(*raw_bits))),
        ),
    }
}

fn base_result(
    request: &CaseRequest<'_>,
    status: CaseStatus,
    reason: CaseReason,
    evidence: Option<&SessionEvidence>,
) -> CaseResult {
    CaseResult {
        status,
        scenario: identity(request.scenario),
        requested_viewport: request.viewport,
        observed_viewport: None,
        rule_span: request.contract.rule_span(),
        rule_line: request.contract.rule_line(),
        object: request.contract.object().as_str().to_owned(),
        selector: request.contract.selector().as_str().to_owned(),
        expected: request.contract.width(),
        measured: None,
        raw_width: None,
        observed_rect: None,
        selection_count: 0,
        present: false,
        displayed: false,
        reason,
        subordinate: Vec::new(),
        evidence: evidence.cloned(),
        storage_sentinel: None,
    }
}

fn identity(scenario: &Scenario) -> ScenarioIdentity {
    ScenarioIdentity {
        url: scenario.url().as_str().to_owned(),
        fixture_id: scenario.fixture_id().to_owned(),
        app_revision: scenario.app_revision().to_owned(),
    }
}

fn evaluate(request: &CaseRequest<'_>, measurement: &Measurement) -> CaseResult {
    let mut result = base_result(
        request,
        CaseStatus::Inconclusive,
        CaseReason::Passed,
        Some(&measurement.evidence),
    );
    result.observed_viewport = Some(measurement.observed_viewport);
    result.raw_width = Some(measurement.object.raw_rect.width);
    result.observed_rect = Some(measurement.object.rect);
    result.selection_count = measurement.object.selection_count;
    result.present = measurement.object.present;
    result.displayed = measurement.object.displayed;
    result
        .storage_sentinel
        .clone_from(&measurement.storage_sentinel.0);
    if let Err((reason, status)) = epoch_matches(request.viewport, measurement.observed_viewport) {
        result.status = status;
        result.reason = reason;
        return result;
    }
    match measurement.object.selection_count {
        0 => return failed_as(result, CaseReason::Absent),
        1 => {}
        count => {
            result.status = CaseStatus::Inconclusive;
            result.reason = CaseReason::Selection { count };
            return result;
        }
    }
    if !measurement.object.displayed {
        return failed_as(result, CaseReason::NotVisible);
    }
    if let Err((reason, status)) = admitted_width(measurement) {
        result.status = status;
        result.reason = reason;
        return result;
    }
    let width = measurement.object.rect.width;
    let Some(pixels) = u32::try_from(width).ok().and_then(CssPixels::new) else {
        result.status = CaseStatus::Inconclusive;
        result.reason = CaseReason::WidthOutOfDomain(format!("measured width {width}"));
        return result;
    };
    result.measured = Some(pixels.get());
    match request.contract.width().classify(pixels) {
        WidthVerdict::Inside => {
            result.status = CaseStatus::Passed;
            result.reason = CaseReason::Passed;
        }
        WidthVerdict::BelowLower { deficit } => {
            result.status = CaseStatus::Failed;
            result.reason = CaseReason::BelowLower { deficit };
        }
        WidthVerdict::AboveUpper { excess } => {
            result.status = CaseStatus::Failed;
            result.reason = CaseReason::AboveUpper { excess };
        }
    }
    result
}

fn failed_as(mut result: CaseResult, reason: CaseReason) -> CaseResult {
    result.status = CaseStatus::Failed;
    result.reason = reason;
    result
}

fn epoch_matches(
    requested: Viewport,
    observed: ObservedViewport,
) -> Result<(), (CaseReason, CaseStatus)> {
    let dimensions_match = observed.width == requested.width()
        && observed.height == requested.height()
        && observed.dpr.total_cmp(&requested.dpr().get()).is_eq();
    let position_matches = observed.scroll_x.total_cmp(&0.0).is_eq()
        && observed.scroll_y.total_cmp(&0.0).is_eq()
        && !observed.mobile;
    if !dimensions_match || !position_matches {
        return Err((
            CaseReason::ViewportMismatch(format!(
                "requested {}x{} at DPR {}, observed {}x{} at DPR {}, scroll ({}, {}), mobile {}",
                requested.width(),
                requested.height(),
                requested.dpr(),
                observed.width,
                observed.height,
                observed.dpr,
                observed.scroll_x,
                observed.scroll_y,
                observed.mobile
            )),
            CaseStatus::Inconclusive,
        ));
    }
    Ok(())
}

fn admitted_width(measurement: &Measurement) -> Result<(), (CaseReason, CaseStatus)> {
    let raw = measurement.object.raw_rect.width;
    if !raw.is_finite() || raw < 0.0 {
        return Err((
            CaseReason::FractionalWidth(format!("raw width {raw}")),
            CaseStatus::Inconclusive,
        ));
    }
    if raw.fract().total_cmp(&0.0).is_ne() {
        return Err((
            CaseReason::FractionalWidth(format!("raw width {raw}")),
            CaseStatus::Inconclusive,
        ));
    }
    let Ok(integer) = u32::try_from(measurement.object.rect.width) else {
        return Err((
            CaseReason::WidthOutOfDomain(format!(
                "integer width {}",
                measurement.object.rect.width
            )),
            CaseStatus::Inconclusive,
        ));
    };
    if raw.total_cmp(&f64::from(integer)).is_ne() {
        return Err((
            CaseReason::EvidenceMismatch(format!(
                "integer width {} and raw width {raw}",
                measurement.object.rect.width
            )),
            CaseStatus::Inconclusive,
        ));
    }
    Ok(())
}
