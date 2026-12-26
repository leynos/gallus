//! Mapping of measurement outcomes and failures into case results.

use super::{
    CaseReason,
    CaseRequest,
    CaseResult,
    CaseStatus,
    Measurement,
    MeasurementFailure,
    MeasurementOutcome,
    Scenario,
    ScenarioIdentity,
    SessionEvidence,
    evaluate::evaluate,
};

/// The execution failures that can accompany one measurement.
pub(super) struct FailureSet {
    pub(super) primary: Option<(CaseStatus, CaseReason)>,
    pub(super) measurement: Option<(CaseStatus, CaseReason)>,
    pub(super) cleanup: Option<(CaseStatus, CaseReason)>,
}

pub(crate) fn outcome_case(request: &CaseRequest<'_>, outcome: &MeasurementOutcome) -> CaseResult {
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
    missing_case(request, failures, outcome.evidence.as_ref())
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
    let (status, primary_reason) = failures.primary.unwrap_or_else(invariant_violation);
    let mut result = failure_case(request, &primary_reason, evidence);
    result.status = status;
    push_other_reasons(
        &mut result.subordinate,
        [failures.measurement, failures.cleanup],
        &primary_reason,
    );
    result
}

fn invariant_violation() -> (CaseStatus, CaseReason) {
    (
        CaseStatus::Error,
        CaseReason::InvariantViolation("no measurement and no failure".to_owned()),
    )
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
    primary_reason: &CaseReason,
    evidence: Option<&SessionEvidence>,
) -> CaseResult {
    let status = match primary_reason {
        CaseReason::Busy
        | CaseReason::Quarantined(_)
        | CaseReason::Unavailable(_)
        | CaseReason::Transport(_)
        | CaseReason::Timeout(_)
        | CaseReason::Protocol(_)
        | CaseReason::Readiness(_)
        | CaseReason::Cancelled
        | CaseReason::Cleanup(_)
        | CaseReason::InvariantViolation(_) => CaseStatus::Error,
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
    base_result(request, status, primary_reason.clone(), evidence)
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
        MeasurementFailure::Cancelled { .. } => (CaseStatus::Error, CaseReason::Cancelled),
    }
}

pub(super) fn base_result(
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
