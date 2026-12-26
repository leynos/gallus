//! Conversion of staged batch rows into typed measurements and outcomes.
//!
//! Rows are read in request order after the protocol parser has verified their
//! command echoes. Setup rows establish the emulation mode, the readiness row
//! proves the marker was visible, and the probe rows carry the viewport and
//! object measurement. A measured pass and a cleanup failure can coexist, so
//! the assembly keeps both for the case evaluator.

use super::{
    Lease,
    protocol::{ProtocolError, Row},
};
use crate::case::{
    BatchOutcome,
    Measurement,
    MeasurementFailure,
    MeasurementOutcome,
    ObjectMeasurement,
    ObservedObject,
    ObservedViewport,
    RawRect,
    SessionEvidence,
    StorageSentinel,
    ZeroCountProbe,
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
    batch: BatchOutcome,
) -> MeasurementOutcome {
    let evidence = Some(lease.evidence(batch));
    match measured {
        Ok(measurement) => MeasurementOutcome {
            measurement: Some(measurement),
            failure: None,
            cleanup,
            evidence,
        },
        Err(failure) => MeasurementOutcome {
            measurement: None,
            failure: Some(failure),
            cleanup,
            evidence,
        },
    }
}

/// Reads the setup rows and returns the emulated mobile flag.
///
/// The setup batch is `open`, `set viewport`, and `navigate`. Every row must
/// succeed; a failed row is reported by its command category without echoing
/// arguments.
pub(super) fn setup_mobile(rows: &[Row]) -> Result<bool, MeasurementFailure> {
    if let Some(failed) = rows.iter().position(|row| !row.is_success()) {
        let category = row_category(rows, failed);
        return Err(MeasurementFailure::Transport(format!(
            "the {category} command failed"
        )));
    }
    row(rows, 1)?
        .boolean("mobile")
        .map_err(|error| protocol_failure(&error))
}

/// Validates the single readiness row.
pub(super) fn readiness_ok(rows: &[Row]) -> Result<(), MeasurementFailure> {
    if rows.iter().all(Row::is_success) {
        Ok(())
    } else {
        Err(MeasurementFailure::Readiness(
            "the readiness marker was not visible".to_owned(),
        ))
    }
}

/// Reads the probe rows into a measurement.
///
/// The probe batch is the first viewport read, selection count, visibility,
/// two box reads separated by two animation frames, a second viewport read,
/// the transform descriptor, and the storage sentinel.
pub(super) fn measurement_from_probe(
    rows: &[Row],
    mobile: bool,
    evidence: SessionEvidence,
) -> Result<Measurement, MeasurementFailure> {
    let failure = rows.iter().position(|row| !row.is_success());
    if failure == Some(0) {
        return Err(MeasurementFailure::Protocol(
            "the viewport probe failed".to_owned(),
        ));
    }
    let observed_viewport = viewport_from(row(rows, 0)?)?.into_observed(mobile);
    let Some(failed) = failure else {
        return complete_measurement_with_evidence(rows, observed_viewport, evidence);
    };
    let count = selection_count(rows)?;
    if count == 0 && is_object_probe(rows, failed) {
        return Ok(zero_count_measurement(
            zero_count_probe(rows)?,
            observed_viewport,
            evidence,
        ));
    }
    // The backend's error text is not echoed: it can contain a navigation URL
    // or query credentials. Only the row index and its command are reported.
    let category = row_category(rows, failed);
    Err(MeasurementFailure::Protocol(format!(
        "the probe pass failed at row {failed} ({category})"
    )))
}

/// Builds the raw facts for a zero-count probe failure.
///
/// The domain evaluator decides whether the facts mean absence or inconsistent
/// evidence. A malformed visibility value is still a protocol failure, even if
/// a successful box probe already establishes the conflict.
fn zero_count_probe(rows: &[Row]) -> Result<ZeroCountProbe, MeasurementFailure> {
    let selection_count = selection_count(rows)?;
    let visibility = match rows.get(2).filter(|row| row.is_success()) {
        Some(row) => Some(
            row.boolean("visible")
                .map_err(|error| protocol_failure(&error))?,
        ),
        None => None,
    };
    let box_probe_succeeded = rows.get(3).is_some_and(Row::is_success);
    Ok(ZeroCountProbe {
        selection_count,
        visibility,
        box_probe_succeeded,
    })
}

fn complete_measurement_with_evidence(
    rows: &[Row],
    observed_viewport: ObservedViewport,
    evidence: SessionEvidence,
) -> Result<Measurement, MeasurementFailure> {
    let count = u64::try_from(
        row(rows, 1)?
            .integer("count")
            .map_err(|error| protocol_failure(&error))?,
    )
    .map_err(|_| MeasurementFailure::Protocol("a negative selection count".to_owned()))?;
    let displayed = row(rows, 2)?
        .boolean("visible")
        .map_err(|error| protocol_failure(&error))?;
    let first_frame = raw_rect(row(rows, 3)?)?;
    let after_frames = raw_rect(row(rows, 5)?)?;
    let final_viewport = viewport_from(row(rows, 6)?)?.into_observed(observed_viewport.mobile);
    let transform = row(rows, 7)?
        .eval_string()
        .map_err(|error| protocol_failure(&error))?;
    let sentinel = row(rows, 8)?
        .optional_string()
        .map_err(|error| protocol_failure(&error))?;
    Ok(Measurement {
        observed_viewport,
        object: ObjectMeasurement::Observed(ObservedObject {
            selection_count: count,
            displayed,
            raw_rect: first_frame,
            after_frames,
            final_viewport,
            transform,
        }),
        storage_sentinel: StorageSentinel(sentinel),
        evidence,
    })
}

fn selection_count(rows: &[Row]) -> Result<u64, MeasurementFailure> {
    let row = row(rows, 1)?;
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
    if index < 2 {
        return false;
    }
    rows.get(index).is_some_and(|row| {
        let command = row.command();
        command.first().map(String::as_str) == Some("is")
            || (command.first().map(String::as_str) == Some("get")
                && command.get(1).map(String::as_str) == Some("box"))
    })
}

const fn zero_count_measurement(
    probe: ZeroCountProbe,
    observed_viewport: ObservedViewport,
    evidence: SessionEvidence,
) -> Measurement {
    Measurement {
        observed_viewport,
        object: ObjectMeasurement::ZeroCount(probe),
        storage_sentinel: StorageSentinel(None),
        evidence,
    }
}

fn row(rows: &[Row], index: usize) -> Result<&Row, MeasurementFailure> {
    rows.get(index).ok_or_else(|| {
        MeasurementFailure::Protocol(format!("the batch response has no row {index}"))
    })
}

fn row_category(rows: &[Row], index: usize) -> &str {
    rows.get(index)
        .and_then(|row| row.command().first())
        .map_or("unknown", String::as_str)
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

impl ViewportValues {
    const fn into_observed(self, mobile: bool) -> ObservedViewport {
        ObservedViewport {
            width: self.width,
            height: self.height,
            dpr: self.dpr,
            scroll_x: self.scroll_x,
            scroll_y: self.scroll_y,
            client_width: self.client_width,
            client_height: self.client_height,
            mobile,
        }
    }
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

fn protocol_failure(error: &ProtocolError) -> MeasurementFailure {
    MeasurementFailure::Protocol(error.to_string())
}
