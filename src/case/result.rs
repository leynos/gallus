//! Case status, reasons, and the bounded result object.

use super::{ObservedViewport, Rect, SessionEvidence, Viewport};
use crate::{contract::Span, width::WidthRange};

/// A case's aggregate status.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CaseStatus {
    /// All required predicates passed on valid evidence.
    Passed,
    /// Valid evidence establishes a violation.
    Failed,
    /// Required evidence or capability was unavailable.
    Inconclusive,
    /// Transport, readiness, protocol, or cleanup failed.
    Error,
}

/// Why a case reached its status.
#[derive(Debug, Clone, PartialEq)]
pub enum CaseReason {
    /// The measurement satisfied the range.
    Passed,
    /// The measurement fell below the lower bound.
    BelowLower {
        /// The recorded distance below the bound.
        deficit: u32,
    },
    /// The measurement rose above the upper bound.
    AboveUpper {
        /// The recorded distance above the bound.
        excess: u32,
    },
    /// The object does not exist.
    Absent,
    /// The object exists but is not displayed.
    NotVisible,
    /// Another case holds the adapter.
    Busy,
    /// The adapter is quarantined.
    Quarantined(String),
    /// The runtime is unavailable.
    Unavailable(String),
    /// The transport failed.
    Transport(String),
    /// A phase timed out.
    Timeout(String),
    /// A backend response was malformed.
    Protocol(String),
    /// Readiness failed.
    Readiness(String),
    /// Cancellation stopped the case before it completed.
    Cancelled,
    /// The selector matched an ambiguous number of elements.
    Selection {
        /// The observed count.
        count: u64,
    },
    /// The observed viewport differs from the request.
    ViewportMismatch(String),
    /// Geometry changed between frames.
    UnstableGeometry,
    /// The raw width is not a whole number of CSS pixels.
    FractionalWidth(String),
    /// The width lies outside the admitted domain.
    WidthOutOfDomain(String),
    /// The integer and raw rectangles disagree.
    EvidenceMismatch(String),
    /// Cleanup failed after the pass.
    Cleanup(String),
    /// Geometry or the viewport changed during the pass.
    Unstable(String),
    /// The browser cannot supply geometry in the admitted domain.
    Capability(String),
    /// The evaluator received neither a measurement nor a failure.
    InvariantViolation(String),
}

impl CaseReason {
    /// Returns a stable name for diagnostics and the Python boundary.
    ///
    /// # Returns
    ///
    /// The stable snake-case reason name.
    #[must_use]
    pub const fn name(&self) -> &'static str {
        match self {
            Self::Passed => "passed",
            Self::BelowLower { .. } => "below_lower",
            Self::AboveUpper { .. } => "above_upper",
            Self::Absent => "absent",
            Self::NotVisible => "not_visible",
            Self::Busy => "busy",
            Self::Quarantined(_) => "quarantined",
            Self::Unavailable(_) => "unavailable",
            Self::Transport(_) => "transport",
            Self::Timeout(_) => "timeout",
            Self::Protocol(_) => "protocol",
            Self::Readiness(_) => "readiness",
            Self::Cancelled => "cancelled",
            Self::Selection { .. } => "ambiguous_selection",
            Self::ViewportMismatch(_) => "viewport_mismatch",
            Self::UnstableGeometry => "unstable_geometry",
            Self::FractionalWidth(_) => "fractional_width",
            Self::WidthOutOfDomain(_) => "width_out_of_domain",
            Self::EvidenceMismatch(_) => "evidence_mismatch",
            Self::Cleanup(_) => "cleanup",
            Self::Unstable(_) => "unstable",
            Self::Capability(_) => "capability",
            Self::InvariantViolation(_) => "invariant_violation",
        }
    }

    /// Returns the bound-violation distance, when the reason carries one.
    ///
    /// # Returns
    ///
    /// The recorded pixel distance for [`Self::BelowLower`] or
    /// [`Self::AboveUpper`], or `None` for other reasons. The classifier emits
    /// positive distances, but these public variants can be constructed with
    /// zero.
    #[must_use]
    pub const fn distance(&self) -> Option<u32> {
        match self {
            Self::BelowLower { deficit } => Some(*deficit),
            Self::AboveUpper { excess } => Some(*excess),
            _ => None,
        }
    }

    /// Returns the human-readable detail, when the reason carries one.
    ///
    /// # Returns
    ///
    /// The detail text, or `None` for reasons without detail.
    #[must_use]
    pub fn detail(&self) -> Option<&str> {
        match self {
            Self::Quarantined(detail)
            | Self::Unavailable(detail)
            | Self::Transport(detail)
            | Self::Timeout(detail)
            | Self::Protocol(detail)
            | Self::Readiness(detail)
            | Self::ViewportMismatch(detail)
            | Self::FractionalWidth(detail)
            | Self::WidthOutOfDomain(detail)
            | Self::EvidenceMismatch(detail)
            | Self::Cleanup(detail)
            | Self::Unstable(detail)
            | Self::Capability(detail)
            | Self::InvariantViolation(detail) => Some(detail),
            _ => None,
        }
    }
}

impl CaseStatus {
    /// Returns a stable name for diagnostics and the Python boundary.
    ///
    /// # Returns
    ///
    /// The stable lower-case status name.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Passed => "passed",
            Self::Failed => "failed",
            Self::Inconclusive => "inconclusive",
            Self::Error => "error",
        }
    }
}

/// The identity of a case's inputs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScenarioIdentity {
    /// The scenario URL.
    pub url: String,
    /// The fixture identifier.
    pub fixture_id: String,
    /// The application revision.
    pub app_revision: String,
}

/// One case's result.
#[derive(Debug, Clone, PartialEq)]
pub struct CaseResult {
    pub(super) status: CaseStatus,
    pub(super) scenario: ScenarioIdentity,
    pub(super) requested_viewport: Viewport,
    pub(super) observed_viewport: Option<ObservedViewport>,
    pub(super) rule_span: Span,
    pub(super) rule_line: u32,
    pub(super) object: String,
    pub(super) selector: String,
    pub(super) expected: WidthRange,
    pub(super) measured: Option<u32>,
    pub(super) raw_width: Option<f64>,
    pub(super) observed_rect: Option<Rect>,
    pub(super) selection_count: u64,
    pub(super) present: bool,
    pub(super) displayed: bool,
    pub(super) reason: CaseReason,
    pub(super) subordinate: Vec<CaseReason>,
    pub(super) evidence: Option<SessionEvidence>,
    pub(super) storage_sentinel: Option<String>,
}

impl CaseResult {
    /// Returns the aggregate status.
    ///
    /// # Returns
    ///
    /// The aggregate [`CaseStatus`].
    #[must_use]
    pub const fn status(&self) -> CaseStatus { self.status }

    /// Returns the scenario identity.
    ///
    /// # Returns
    ///
    /// The identity of the scenario that was measured.
    #[must_use]
    pub const fn scenario(&self) -> &ScenarioIdentity { &self.scenario }

    /// Returns the requested viewport.
    ///
    /// # Returns
    ///
    /// The viewport requested for the case.
    #[must_use]
    pub const fn requested_viewport(&self) -> Viewport { self.requested_viewport }

    /// Returns the observed viewport.
    ///
    /// # Returns
    ///
    /// The viewport observed by the adapter, when it was recorded.
    #[must_use]
    pub const fn observed_viewport(&self) -> Option<ObservedViewport> { self.observed_viewport }

    /// Returns the rule span.
    ///
    /// # Returns
    ///
    /// The half-open byte span of the width rule.
    #[must_use]
    pub const fn rule_span(&self) -> Span { self.rule_span }

    /// Returns the one-based line of the width rule.
    ///
    /// # Returns
    ///
    /// The rule's line number in the original source.
    #[must_use]
    pub const fn rule_line(&self) -> u32 { self.rule_line }

    /// Returns the object name.
    ///
    /// # Returns
    ///
    /// The object name declared in the contract.
    #[must_use]
    pub fn object(&self) -> &str { &self.object }

    /// Returns the selector.
    ///
    /// # Returns
    ///
    /// The selector text from the contract.
    #[must_use]
    pub fn selector(&self) -> &str { &self.selector }

    /// Returns the expected range.
    ///
    /// # Returns
    ///
    /// The inclusive expected width range.
    #[must_use]
    pub const fn expected(&self) -> WidthRange { self.expected }

    /// Returns the measured integer width.
    ///
    /// # Returns
    ///
    /// The admitted width in CSS pixels, when a measurement was taken.
    #[must_use]
    pub const fn measured(&self) -> Option<u32> { self.measured }

    /// Returns the raw subpixel width.
    ///
    /// # Returns
    ///
    /// The raw width, including the synthetic `0.0` recorded for an absent
    /// object, or `None` when raw evidence was not retained.
    #[must_use]
    pub const fn raw_width(&self) -> Option<f64> { self.raw_width }

    /// Returns the observed integer rectangle.
    ///
    /// # Returns
    ///
    /// The admitted rectangle, including the synthetic all-zero rectangle
    /// recorded for an absent object, or `None` when geometry was not admitted.
    #[must_use]
    pub const fn observed_rect(&self) -> Option<Rect> { self.observed_rect }

    /// Returns the number of matching elements.
    ///
    /// # Returns
    ///
    /// The observed selection count, or zero when none was recorded.
    #[must_use]
    pub const fn selection_count(&self) -> u64 { self.selection_count }

    /// Reports whether the object is present.
    ///
    /// # Returns
    ///
    /// `true` when at least one element matched.
    #[must_use]
    pub const fn present(&self) -> bool { self.present }

    /// Reports whether the object is displayed.
    ///
    /// # Returns
    ///
    /// `true` when the matched element was displayed.
    #[must_use]
    pub const fn displayed(&self) -> bool { self.displayed }

    /// Returns the primary reason.
    ///
    /// # Returns
    ///
    /// The primary [`CaseReason`].
    #[must_use]
    pub const fn reason(&self) -> &CaseReason { &self.reason }

    /// Returns the subordinate reasons retained with the primary reason.
    ///
    /// # Returns
    ///
    /// The subordinate reasons in observation order.
    #[must_use]
    pub fn subordinate(&self) -> &[CaseReason] { &self.subordinate }

    /// Returns the session evidence.
    ///
    /// # Returns
    ///
    /// The owned session evidence, when a session was created.
    #[must_use]
    pub const fn evidence(&self) -> Option<&SessionEvidence> { self.evidence.as_ref() }

    /// Returns the storage sentinel observed after navigation.
    ///
    /// # Returns
    ///
    /// The sentinel value, when one was read.
    #[must_use]
    pub fn storage_sentinel(&self) -> Option<&str> { self.storage_sentinel.as_deref() }

    /// Reports whether every required predicate passed on valid evidence.
    ///
    /// # Returns
    ///
    /// `true` when the aggregate status is [`CaseStatus::Passed`].
    #[must_use]
    pub const fn is_passed(&self) -> bool { matches!(self.status, CaseStatus::Passed) }
}
