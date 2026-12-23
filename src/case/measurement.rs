//! The measurement port and its typed evidence.
//!
//! These types are browser-independent. A measurement outcome can carry both a
//! completed measurement and a later cleanup failure, so a confirmed violation
//! is never discarded when teardown fails.

use thiserror::Error;

use super::CaseRequest;

/// The viewport the browser actually established.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ObservedViewport {
    /// Layout width.
    pub width: u32,
    /// Layout height.
    pub height: u32,
    /// Device pixel ratio.
    pub dpr: f64,
    /// Horizontal scroll offset.
    pub scroll_x: f64,
    /// Vertical scroll offset.
    pub scroll_y: f64,
    /// Document client width.
    pub client_width: u32,
    /// Document client height.
    pub client_height: u32,
    /// Whether the browser reports a mobile emulation mode.
    pub mobile: bool,
}

/// An integer rectangle in CSS pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rect {
    /// Left edge.
    pub left: i64,
    /// Top edge.
    pub top: i64,
    /// Border-box width.
    pub width: i64,
    /// Border-box height.
    pub height: i64,
}

/// A raw subpixel rectangle from `getBoundingClientRect`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RawRect {
    /// Left edge.
    pub left: f64,
    /// Top edge.
    pub top: f64,
    /// Border-box width.
    pub width: f64,
    /// Border-box height.
    pub height: f64,
}

/// Raw facts from a probe pass whose selection count was zero and whose later
/// object probe failed.
///
/// The adapter reports these facts without deciding whether they mean absence
/// or inconsistent evidence; that policy belongs to the domain evaluator.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ZeroCountProbe {
    /// The observed selection count.
    pub selection_count: u64,
    /// The successful `is visible` value, or `None` when that probe failed.
    pub visibility: Option<bool>,
    /// Whether the first `get box` probe succeeded.
    pub box_probe_succeeded: bool,
}

/// The raw object evidence from one read-only probe pass.
///
/// The adapter reports what it observed without applying measurement policy:
/// the domain evaluator decides whether the raw evidence is admissible.
#[derive(Debug, Clone, PartialEq)]
pub enum ObjectMeasurement {
    /// The selection count was zero and a later object probe failed; the raw
    /// facts let the domain decide between absence and inconsistent evidence.
    ZeroCount(ZeroCountProbe),
    /// Every probe succeeded; the fields are raw evidence for the domain policy.
    Observed(ObservedObject),
}

/// Raw evidence from a completed probe pass.
#[derive(Debug, Clone, PartialEq)]
pub struct ObservedObject {
    /// Number of elements matching the selector.
    pub selection_count: u64,
    /// Whether the element is displayed.
    pub displayed: bool,
    /// The first frame's raw subpixel rectangle.
    pub raw_rect: RawRect,
    /// The raw rectangle after two animation frames.
    pub after_frames: RawRect,
    /// The viewport observed after the frames.
    pub final_viewport: ObservedViewport,
    /// The computed transform and zoom descriptor, or `"none"`.
    pub transform: String,
}

/// A storage sentinel read after navigation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StorageSentinel(pub Option<String>);

/// Whether the staged batch sequence completed and with what outcome.
///
/// The adapter classifies the raw process exit status across its setup,
/// readiness and probe invocations into this domain outcome at the port
/// boundary; raw exit codes remain adapter telemetry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BatchOutcome {
    /// Every stage exited with a zero status and the probe validated.
    Completed,
    /// At least one stage exited with a non-zero status.
    Failed,
    /// The sequence did not complete and no non-zero exit was observed.
    Unobserved,
}

impl BatchOutcome {
    /// Returns a stable name for diagnostics and the Python boundary.
    ///
    /// # Returns
    ///
    /// The stable snake-case outcome name.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Completed => "completed",
            Self::Failed => "failed",
            Self::Unobserved => "unobserved",
        }
    }
}

/// The owned session that produced a measurement.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionEvidence {
    /// The unique session name.
    pub session: String,
    /// The unique namespace.
    pub namespace: String,
    /// The adapter's lease generation.
    pub generation: u64,
    /// The domain-level outcome of the batch process.
    pub batch: BatchOutcome,
}

/// Valid evidence from a measurement pass.
#[derive(Debug, Clone, PartialEq)]
pub struct Measurement {
    /// Observed viewport.
    pub observed_viewport: ObservedViewport,
    /// Observed object.
    pub object: ObjectMeasurement,
    /// Storage sentinel value, when read.
    pub storage_sentinel: StorageSentinel,
    /// Session identity.
    pub evidence: SessionEvidence,
}

/// Why a measurement produced no valid evidence.
///
/// These are domain execution-failure categories, not adapter implementation
/// terms: the adapter maps its native errors into them at the port boundary so
/// the case result and Python exceptions share one stable contract.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum MeasurementFailure {
    /// Another case already holds the adapter.
    #[error("the measurement adapter is busy with another case")]
    Busy,
    /// A previous cleanup failure blocks reuse.
    #[error("the measurement adapter is quarantined: {0}")]
    Quarantined(String),
    /// The executable or browser is unavailable.
    #[error("the measurement runtime is unavailable: {0}")]
    Unavailable(String),
    /// The process transport failed.
    #[error("the measurement transport failed: {0}")]
    Transport(String),
    /// The phase exceeded its budget.
    #[error("the measurement timed out during {phase}")]
    Timeout {
        /// The bounded phase name.
        phase: String,
    },
    /// A backend response was malformed.
    #[error("the measurement protocol was violated: {0}")]
    Protocol(String),
    /// The readiness marker never appeared.
    #[error("readiness failed: {0}")]
    Readiness(String),
    /// Cleanup did not complete.
    #[error("cleanup failed: {0}")]
    Cleanup(String),
    /// Cancellation stopped the measurement before it completed.
    #[error("the measurement was cancelled")]
    Cancelled {
        /// Exit status observed before cancellation stopped collection.
        observed_exit: Option<i32>,
    },
}

impl MeasurementFailure {
    /// Returns the non-zero exit status observed before cancellation, when the
    /// failure carries one.
    ///
    /// # Returns
    ///
    /// `Some(status)` for a cancellation that preserved an observed non-zero
    /// exit, otherwise `None`.
    #[must_use]
    pub const fn observed_nonzero_exit(&self) -> Option<i32> {
        match self {
            Self::Cancelled {
                observed_exit: Some(status),
            } if *status != 0 => Some(*status),
            _ => None,
        }
    }
}

/// The outcome of one measurement attempt.
///
/// A measurement and a later failure may coexist: the case keeps its confirmed
/// violation while the execution status reports the failure.
#[derive(Debug, Clone, PartialEq)]
pub struct MeasurementOutcome {
    /// Valid evidence, when the read-only pass completed.
    pub measurement: Option<Measurement>,
    /// A failure that occurred before or during the pass.
    pub failure: Option<MeasurementFailure>,
    /// A cleanup failure that occurred after the pass.
    pub cleanup: Option<MeasurementFailure>,
    /// Session identity, when a session was created.
    pub evidence: Option<SessionEvidence>,
}

/// A driven port that measures one case.
pub trait MeasurementPort {
    /// Measures the requested case. The implementation never panics and never
    /// retries implicitly.
    ///
    /// # Parameters
    ///
    /// - `request`: the compiled contract, scenario, and requested viewport.
    ///
    /// # Returns
    ///
    /// The measurement outcome, which may carry a completed measurement, a
    /// failure, a later cleanup failure, or evidence alone.
    fn measure(&self, request: &CaseRequest<'_>) -> MeasurementOutcome;
}
