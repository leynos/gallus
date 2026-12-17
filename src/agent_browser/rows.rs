//! Conversion of batch rows into typed measurements and outcomes.
//!
//! Rows are read in request order after the protocol parser has verified their
//! command echoes. A measured pass and a cleanup failure can coexist, so the
//! assembly keeps both for the case evaluator.

use super::{
    Lease,
    protocol::{ProtocolError, Row},
};
use crate::case::{
    Measurement,
    MeasurementFailure,
    MeasurementOutcome,
    ObjectMeasurement,
    ObservedViewport,
    RawRect,
    Rect,
    SessionEvidence,
    StorageSentinel,
};

pub(super) const fn failure_outcome(failure: MeasurementFailure) -> MeasurementOutcome {
    MeasurementOutcome {
        measurement: None,
        failure: Some(failure),
        cleanup: None,
        evidence: None,
    }
}

pub(super) fn assemble(
    measured: Result<Measurement, MeasurementFailure>,
    cleanup: Option<MeasurementFailure>,
    lease: &Lease,
    batch_exit: Option<i32>,
) -> MeasurementOutcome {
    match measured {
        Ok(measurement) => MeasurementOutcome {
            measurement: Some(measurement),
            failure: None,
            cleanup,
            evidence: Some(lease.evidence(batch_exit)),
        },
        Err(failure) => MeasurementOutcome {
            measurement: None,
            failure: Some(failure),
            cleanup,
            evidence: Some(lease.evidence(batch_exit)),
        },
    }
}

pub(super) fn measurement_from_rows(
    rows: &[Row],
    evidence: SessionEvidence,
) -> Result<Measurement, MeasurementFailure> {
    let failure = rows.iter().position(|row| !row.is_success());
    if let Some(failed) = failure {
        let failed_command = rows
            .get(failed)
            .map_or_else(Vec::new, |row| row.command().to_vec());
        if failed_command.first().map(String::as_str) == Some("wait") {
            return Err(MeasurementFailure::Readiness(
                "the readiness marker was not visible".to_owned(),
            ));
        }
        if failed < 4 {
            let category = failed_command.first().map_or("unknown", String::as_str);
            return Err(MeasurementFailure::Transport(format!(
                "the {category} command failed"
            )));
        }
    }
    if failure == Some(4) {
        return Err(MeasurementFailure::Protocol(
            "the viewport probe failed".to_owned(),
        ));
    }
    let viewport = viewport_from(row(rows, 4)?)?;
    let set_row = row(rows, 1)?;
    let mobile = set_row
        .boolean("mobile")
        .map_err(|error| protocol_failure(&error))?;
    let observed_viewport = ObservedViewport {
        width: viewport.width,
        height: viewport.height,
        dpr: viewport.dpr,
        scroll_x: viewport.scroll_x,
        scroll_y: viewport.scroll_y,
        client_width: viewport.client_width,
        client_height: viewport.client_height,
        mobile,
    };
    let Some(failed) = failure else {
        return complete_measurement_with_evidence(rows, observed_viewport, evidence);
    };
    let count = selection_count(rows)?;
    if count == 0 && is_object_probe(rows, failed) {
        return Ok(absent_measurement(observed_viewport, evidence));
    }
    // The backend's error text is not echoed: it can contain a navigation URL
    // or query credentials. Only the row index and its command are reported.
    let category = rows
        .get(failed)
        .and_then(|row| row.command().first())
        .map_or("unknown", String::as_str);
    Err(MeasurementFailure::Protocol(format!(
        "the batch failed at row {failed} ({category})"
    )))
}

fn complete_measurement_with_evidence(
    rows: &[Row],
    observed_viewport: ObservedViewport,
    evidence: SessionEvidence,
) -> Result<Measurement, MeasurementFailure> {
    let count = u64::try_from(
        row(rows, 5)?
            .integer("count")
            .map_err(|error| protocol_failure(&error))?,
    )
    .map_err(|_| MeasurementFailure::Protocol("a negative selection count".to_owned()))?;
    let displayed = row(rows, 6)?
        .boolean("visible")
        .map_err(|error| protocol_failure(&error))?;
    // A zero selection count can race the display probe: a later probe may still
    // report the element visible. Treating that as a pass is unsafe because
    // `present` is derived from the count, so the pairing is rejected as
    // unstable rather than admitted as evidence.
    if count == 0 && displayed {
        return Err(MeasurementFailure::Unstable(
            "the selection count is zero while the object probe reports it visible".to_owned(),
        ));
    }
    let first = rect_evidence(row(rows, 7)?)?;
    let after_frames = rect_evidence(row(rows, 9)?)?;
    if !same_raw(&first.0, &after_frames.0) {
        return Err(MeasurementFailure::Unstable(
            "geometry changed across two animation frames".to_owned(),
        ));
    }
    let final_viewport = viewport_from(row(rows, 10)?)?;
    if !same_viewport(&observed_viewport, &final_viewport) {
        return Err(MeasurementFailure::Unstable(
            "the viewport changed during the measurement pass".to_owned(),
        ));
    }
    let transform = row(rows, 11)?
        .eval_string()
        .map_err(|error| protocol_failure(&error))?;
    if transform != "none" {
        return Err(MeasurementFailure::Capability(format!(
            "the object has a transform or zoom ({transform}) outside the profile"
        )));
    }
    let sentinel = row(rows, 12)?
        .optional_string()
        .map_err(|error| protocol_failure(&error))?;
    Ok(Measurement {
        observed_viewport,
        object: ObjectMeasurement {
            selection_count: count,
            present: count > 0,
            displayed,
            rect: first.1,
            raw_rect: first.0,
        },
        storage_sentinel: StorageSentinel(sentinel),
        evidence,
    })
}

fn selection_count(rows: &[Row]) -> Result<u64, MeasurementFailure> {
    let row = row(rows, 5)?;
    if !row.is_success() {
        return Err(MeasurementFailure::Protocol(
            "the selection count command failed".to_owned(),
        ));
    }
    let count = row
        .integer("count")
        .map_err(|error| protocol_failure(&error))?;
    u64::try_from(count)
        .map_err(|_| MeasurementFailure::Protocol("a negative selection count".to_owned()))
}

fn is_object_probe(rows: &[Row], index: usize) -> bool {
    if index < 6 {
        return false;
    }
    rows.get(index).is_some_and(|row| {
        let command = row.command();
        command.first().map(String::as_str) == Some("is")
            || (command.first().map(String::as_str) == Some("get")
                && command.get(1).map(String::as_str) == Some("box"))
    })
}

const fn absent_measurement(
    observed_viewport: ObservedViewport,
    evidence: SessionEvidence,
) -> Measurement {
    Measurement {
        observed_viewport,
        object: ObjectMeasurement {
            selection_count: 0,
            present: false,
            displayed: false,
            rect: Rect {
                left: 0,
                top: 0,
                width: 0,
                height: 0,
            },
            raw_rect: RawRect {
                left: 0.0,
                top: 0.0,
                width: 0.0,
                height: 0.0,
            },
        },
        storage_sentinel: StorageSentinel(None),
        evidence,
    }
}

fn row(rows: &[Row], index: usize) -> Result<&Row, MeasurementFailure> {
    rows.get(index).ok_or_else(|| {
        MeasurementFailure::Protocol(format!("the batch response has no row {index}"))
    })
}

struct ViewportValues {
    width: u32,
    height: u32,
    dpr: f64,
    scroll_x: f64,
    scroll_y: f64,
    client_width: u32,
    client_height: u32,
}

fn viewport_from(row: &Row) -> Result<ViewportValues, MeasurementFailure> {
    let values = row
        .result()
        .get("result")
        .and_then(serde_json::Value::as_array)
        .ok_or_else(|| {
            MeasurementFailure::Protocol("the viewport result is not an array".to_owned())
        })?;
    if values.len() != 7 {
        return Err(MeasurementFailure::Protocol(
            "the viewport result must have seven values".to_owned(),
        ));
    }
    let width = dimension(values, 0)?;
    let height = dimension(values, 1)?;
    let client_width = dimension(values, 5)?;
    let client_height = dimension(values, 6)?;
    let dpr = value_number(values, 2)?;
    let scroll_x = value_number(values, 3)?;
    let scroll_y = value_number(values, 4)?;
    Ok(ViewportValues {
        width,
        height,
        dpr,
        scroll_x,
        scroll_y,
        client_width,
        client_height,
    })
}

fn dimension(values: &[serde_json::Value], index: usize) -> Result<u32, MeasurementFailure> {
    let value = values
        .get(index)
        .and_then(serde_json::Value::as_u64)
        .ok_or_else(|| {
            MeasurementFailure::Protocol(format!(
                "viewport value {index} is not an unsigned integer"
            ))
        })?;
    u32::try_from(value).map_err(|_| {
        MeasurementFailure::Protocol(format!("viewport value {index} is out of range"))
    })
}

fn value_number(values: &[serde_json::Value], index: usize) -> Result<f64, MeasurementFailure> {
    values
        .get(index)
        .and_then(serde_json::Value::as_f64)
        .ok_or_else(|| {
            MeasurementFailure::Protocol(format!("viewport value {index} is not numeric"))
        })
}

fn rect_from(row: &Row) -> Result<(RawRect, Rect), MeasurementFailure> {
    let raw = raw_rect(row)?;
    let rect = Rect {
        left: integer(raw.left)?,
        top: integer(raw.top)?,
        width: integer(raw.width)?,
        height: integer(raw.height)?,
    };
    Ok((raw, rect))
}

/// Reads the four subpixel rectangle fields, rejecting a malformed row.
fn raw_rect(row: &Row) -> Result<RawRect, MeasurementFailure> {
    Ok(RawRect {
        left: row.number("x").map_err(|error| protocol_failure(&error))?,
        top: row.number("y").map_err(|error| protocol_failure(&error))?,
        width: row
            .number("width")
            .map_err(|error| protocol_failure(&error))?,
        height: row
            .number("height")
            .map_err(|error| protocol_failure(&error))?,
    })
}

/// Parses a rectangle, keeping the raw subpixel width for a fractional failure.
///
/// Only a fractional *width* supplies `FractionalWidth` evidence; a fractional
/// offset is still a capability failure, but it is preserved as-is rather than
/// misattributed to the width. A missing or non-numeric field is a protocol
/// error, so a malformed response never masquerades as a fractional width.
fn rect_evidence(row: &Row) -> Result<(RawRect, Rect), MeasurementFailure> {
    match rect_from(row) {
        Ok(values) => Ok(values),
        Err(failure @ MeasurementFailure::Capability(_)) if is_fractional_only_at_width(row) => {
            let raw_bits = row.number("width").unwrap_or(f64::NAN).to_bits();
            Err(MeasurementFailure::FractionalWidth {
                raw_bits,
                detail: capability_detail(&failure),
            })
        }
        Err(failure) => Err(failure),
    }
}

/// Reports whether the width is the only non-integral axis.
fn is_fractional_only_at_width(row: &Row) -> bool {
    let is_integral = |field: &str| {
        row.number(field)
            .is_ok_and(|value| value.is_finite() && value.fract().total_cmp(&0.0).is_eq())
    };
    row.number("width")
        .is_ok_and(|width| width.is_finite() && width.fract().total_cmp(&0.0).is_ne())
        && ["x", "y", "height"].into_iter().all(is_integral)
}

#[expect(
    clippy::cast_possible_truncation,
    reason = "the finite integral bounds below make the cast exact"
)]
fn integer(value: f64) -> Result<i64, MeasurementFailure> {
    if value.fract().total_cmp(&0.0).is_ne() || !value.is_finite() {
        return Err(MeasurementFailure::Capability(format!(
            "fractional geometry {value} is outside the integer profile"
        )));
    }
    if value < -9_007_199_254_740_992.0 || value > 9_007_199_254_740_992.0 {
        return Err(MeasurementFailure::Capability(format!(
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

fn same_viewport(left: &ObservedViewport, right: &ViewportValues) -> bool {
    left.width == right.width
        && left.height == right.height
        && left.client_width == right.client_width
        && left.client_height == right.client_height
        && left.dpr.total_cmp(&right.dpr).is_eq()
        && left.scroll_x.total_cmp(&right.scroll_x).is_eq()
        && left.scroll_y.total_cmp(&right.scroll_y).is_eq()
}

fn capability_detail(failure: &MeasurementFailure) -> String {
    match failure {
        MeasurementFailure::Capability(detail) => detail.clone(),
        other => other.to_string(),
    }
}

fn protocol_failure(error: &ProtocolError) -> MeasurementFailure {
    MeasurementFailure::Protocol(error.to_string())
}
