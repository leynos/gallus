//! Pure evaluation of one measurement against one compiled contract.
//!
//! The adapter reports raw evidence; this module applies the profile's
//! measurement policy (zero-count consistency, frame and viewport stability,
//! transform admission, and integer geometry) before classifying the width.

use super::{
    CaseReason,
    CaseRequest,
    CaseResult,
    CaseStatus,
    Measurement,
    MeasurementPort,
    ObjectMeasurement,
    ObservedObject,
    ObservedViewport,
    RawRect,
    Rect,
    Viewport,
    ZeroCountProbe,
    outcome::{base_result, outcome_case},
};
use crate::width::{CssPixels, WidthVerdict};

/// Runs one case through the port and the pure evaluator.
#[must_use]
pub fn check(port: &impl MeasurementPort, request: &CaseRequest<'_>) -> CaseResult {
    let outcome = port.measure(request);
    outcome_case(request, &outcome)
}

pub(super) fn evaluate(request: &CaseRequest<'_>, measurement: &Measurement) -> CaseResult {
    let mut result = base_result(
        request,
        CaseStatus::Inconclusive,
        CaseReason::Passed,
        Some(&measurement.evidence),
    );
    result.observed_viewport = Some(measurement.observed_viewport);
    result
        .storage_sentinel
        .clone_from(&measurement.storage_sentinel.0);
    match &measurement.object {
        ObjectMeasurement::ZeroCount(probe) => {
            evaluate_zero_count(request, measurement.observed_viewport, probe, result)
        }
        ObjectMeasurement::Observed(object) => {
            evaluate_observed(request, measurement.observed_viewport, object, result)
        }
    }
}

fn evaluate_zero_count(
    request: &CaseRequest<'_>,
    observed_viewport: ObservedViewport,
    probe: &ZeroCountProbe,
    mut result: CaseResult,
) -> CaseResult {
    // Record the probe's count and presence before any policy rejection so a
    // nonzero count supplied by another port still reports what it matched.
    record_selection(&mut result, probe.selection_count, false);
    if probe.selection_count != 0 {
        return finish(
            result,
            CaseStatus::Inconclusive,
            CaseReason::Selection {
                count: probe.selection_count,
            },
        );
    }
    if zero_count_conflicts_with_evidence(probe) {
        return finish(
            result,
            CaseStatus::Inconclusive,
            CaseReason::Unstable(
                "the selection count is zero while an object probe reported evidence".to_owned(),
            ),
        );
    }
    evaluate_absent(request, observed_viewport, result)
}

/// Reports whether a zero selection count conflicts with object evidence.
///
/// A successful box probe or a successful visibility probe reporting `true`
/// proves an object was observed, so the zero count cannot be reported as
/// absence. A failed visibility probe contributes no evidence either way.
fn zero_count_conflicts_with_evidence(probe: &ZeroCountProbe) -> bool {
    probe.box_probe_succeeded || probe.visibility == Some(true)
}

fn evaluate_absent(
    request: &CaseRequest<'_>,
    observed_viewport: ObservedViewport,
    mut result: CaseResult,
) -> CaseResult {
    result.raw_width = Some(0.0);
    result.observed_rect = Some(Rect {
        left: 0,
        top: 0,
        width: 0,
        height: 0,
    });
    if let Err((reason, status)) = epoch_matches(request.viewport, observed_viewport) {
        result.status = status;
        result.reason = reason;
        return result;
    }
    failed_as(result, CaseReason::Absent)
}

fn evaluate_observed(
    request: &CaseRequest<'_>,
    observed_viewport: ObservedViewport,
    object: &ObservedObject,
    mut result: CaseResult,
) -> CaseResult {
    // Record the observed selection metadata before admission so a rejected
    // geometry, transform or unstable evidence still reports what was matched.
    record_selection(&mut result, object.selection_count, object.displayed);
    let admitted = match admit_object(object, observed_viewport) {
        Ok(admitted) => admitted,
        Err(reason) => {
            if matches!(
                &reason,
                CaseReason::FractionalWidth(_) | CaseReason::WidthOutOfDomain(_)
            ) {
                result.raw_width = Some(object.raw_rect.width);
            }
            return finish(result, CaseStatus::Inconclusive, reason);
        }
    };
    result.raw_width = Some(admitted.raw.width);
    result.observed_rect = Some(admitted.rect);
    if let Err((reason, status)) = epoch_matches(request.viewport, observed_viewport) {
        return finish(result, status, reason);
    }
    if object.selection_count != 1 {
        return finish(
            result,
            CaseStatus::Inconclusive,
            CaseReason::Selection {
                count: object.selection_count,
            },
        );
    }
    if !object.displayed {
        return failed_as(result, CaseReason::NotVisible);
    }
    let width = admitted.rect.width;
    let pixels = match admitted_width(admitted.raw.width, width) {
        Ok(pixels) => pixels,
        Err(reason) => return finish(result, CaseStatus::Inconclusive, reason),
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

struct AdmittedObject {
    raw: RawRect,
    rect: Rect,
}

fn admit_object(
    object: &ObservedObject,
    observed_viewport: ObservedViewport,
) -> Result<AdmittedObject, CaseReason> {
    if object.selection_count == 0 {
        return Err(CaseReason::Unstable(
            "the selection count is zero while the object probes succeeded".to_owned(),
        ));
    }
    let raw = object.raw_rect;
    // Frame stability is established before geometry admission so a changing
    // fractional width is reported as unstable evidence rather than attributed
    // to the width of whichever frame happened to be checked first.
    if !same_raw(&raw, &object.after_frames) {
        return Err(CaseReason::UnstableGeometry);
    }
    let rect = admit_rect(raw)?;
    if !same_viewport(&observed_viewport, &object.final_viewport) {
        return Err(CaseReason::Unstable(
            "the viewport changed during the measurement pass".to_owned(),
        ));
    }
    if object.transform != "none" {
        return Err(CaseReason::Capability(format!(
            "the object has a transform or zoom ({}) outside the profile",
            object.transform
        )));
    }
    Ok(AdmittedObject { raw, rect })
}

fn admitted_width(raw: f64, width: i64) -> Result<CssPixels, CaseReason> {
    if raw < 0.0 {
        return Err(CaseReason::WidthOutOfDomain(format!("raw width {raw}")));
    }
    let Ok(unsigned) = u32::try_from(width) else {
        return Err(CaseReason::WidthOutOfDomain(format!(
            "integer width {width}"
        )));
    };
    CssPixels::new(unsigned)
        .ok_or_else(|| CaseReason::WidthOutOfDomain(format!("measured width {width}")))
}

const fn record_selection(result: &mut CaseResult, selection_count: u64, displayed: bool) {
    result.selection_count = selection_count;
    result.present = selection_count > 0;
    result.displayed = displayed;
}

fn finish(mut result: CaseResult, status: CaseStatus, reason: CaseReason) -> CaseResult {
    result.status = status;
    result.reason = reason;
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

fn admit_rect(raw: RawRect) -> Result<Rect, CaseReason> {
    if is_fractional_only_at_width(&raw) {
        let detail = format!(
            "fractional geometry {} is outside the integer profile",
            raw.width
        );
        return Err(CaseReason::FractionalWidth(format!(
            "{} ({detail})",
            raw.width
        )));
    }
    Ok(Rect {
        left: integer(raw.left)?,
        top: integer(raw.top)?,
        width: integer(raw.width)?,
        height: integer(raw.height)?,
    })
}

/// Reports whether the width is the only non-integral axis.
fn is_fractional_only_at_width(raw: &RawRect) -> bool {
    let is_integral = |value: f64| value.is_finite() && value.fract().total_cmp(&0.0).is_eq();
    raw.width.is_finite()
        && raw.width.fract().total_cmp(&0.0).is_ne()
        && [raw.left, raw.top, raw.height].into_iter().all(is_integral)
}

#[expect(
    clippy::cast_possible_truncation,
    reason = "the finite integral bounds below make the cast exact"
)]
fn integer(value: f64) -> Result<i64, CaseReason> {
    if value.fract().total_cmp(&0.0).is_ne() || !value.is_finite() {
        return Err(CaseReason::Capability(format!(
            "fractional geometry {value} is outside the integer profile"
        )));
    }
    if value < -9_007_199_254_740_992.0 || value > 9_007_199_254_740_992.0 {
        return Err(CaseReason::Capability(format!(
            "geometry {value} is outside the exact rectangle domain"
        )));
    }
    Ok(value as i64)
}

fn same_raw(left: &RawRect, right: &RawRect) -> bool {
    left.left.total_cmp(&right.left).is_eq()
        && left.top.total_cmp(&right.top).is_eq()
        && left.width.total_cmp(&right.width).is_eq()
        && left.height.total_cmp(&right.height).is_eq()
}

fn same_viewport(left: &ObservedViewport, right: &ObservedViewport) -> bool {
    left.width == right.width
        && left.height == right.height
        && left.client_width == right.client_width
        && left.client_height == right.client_height
        && left.dpr.total_cmp(&right.dpr).is_eq()
        && left.scroll_x.total_cmp(&right.scroll_x).is_eq()
        && left.scroll_y.total_cmp(&right.scroll_y).is_eq()
}
