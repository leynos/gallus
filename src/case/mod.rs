//! Case orchestration and the pure result algebra.
//!
//! A case binds one compiled contract to one scenario and viewport. A
//! measurement port supplies typed evidence from a browser adapter; this
//! module validates that evidence, classifies the width with the production
//! kernel, and preserves a confirmed violation when later evidence fails.
//! Nothing here starts a process, reads the environment, or parses JSON.

mod evaluate;
mod input;
mod measurement;
mod outcome;
mod result;
#[cfg(test)]
mod width_case;
#[cfg(test)]
mod width_case_support;
#[cfg(test)]
mod width_policy;

pub use evaluate::check;
pub use input::{
    CaseRequest,
    Dpr,
    MAX_DPR,
    MAX_SELECTOR_BYTES,
    MAX_URL_BYTES,
    MAX_VIEWPORT_DIMENSION,
    Scenario,
    Selector,
    Url,
    Viewport,
};
pub use measurement::{
    BatchOutcome,
    Measurement,
    MeasurementFailure,
    MeasurementOutcome,
    MeasurementPort,
    ObjectMeasurement,
    ObservedObject,
    ObservedViewport,
    RawRect,
    Rect,
    SessionEvidence,
    StorageSentinel,
    ZeroCountProbe,
};
pub use result::{CaseReason, CaseResult, CaseStatus, ScenarioIdentity};
