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

fn outcome_case(request: &CaseRequest<'_>, outcome: &MeasurementOutcome) -> CaseResult {
    let Some(measurement) = &outcome.measurement else {
        let primary = outcome.failure.as_ref().or(outcome.cleanup.as_ref());
        let mut result = failure_case(request, primary, outcome.evidence.as_ref());
        if let (Some(failure), Some(cleanup)) = (&outcome.failure, &outcome.cleanup) {
            let (_, reason) = failure_status(failure);
            let (_, cleanup_reason) = failure_status(cleanup);
            if reason != cleanup_reason {
                result.subordinate.push(cleanup_reason);
            }
        }
        return result;
    };
    let base = evaluate(request, measurement);
    let primary = outcome.failure.as_ref().or(outcome.cleanup.as_ref());
    let Some(failure) = primary else { return base };
    let (status, reason) = failure_status(failure);
    let mut subordinate = vec![base.reason];
    if let (Some(_failure), Some(cleanup)) = (&outcome.failure, &outcome.cleanup) {
        let (_, cleanup_reason) = failure_status(cleanup);
        subordinate.push(cleanup_reason);
    }
    CaseResult {
        status,
        reason,
        subordinate,
        ..base
    }
}

fn failure_case(
    request: &CaseRequest<'_>,
    failure: Option<&MeasurementFailure>,
    evidence: Option<&SessionEvidence>,
) -> CaseResult {
    let (status, reason) = failure.map_or_else(
        || {
            (
                CaseStatus::Error,
                CaseReason::Protocol("no measurement and no failure".to_owned()),
            )
        },
        failure_status,
    );
    base_result(request, status, reason, evidence)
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
