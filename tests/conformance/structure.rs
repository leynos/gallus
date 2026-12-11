//! Normalized structures projected from Galen's parsed specifications.
//!
//! Galen's own classes carry a great deal of incidental detail: map ordering,
//! Java object identity, generated identifiers, and prose diagnostics. The
//! conformance harness compares only what the compatibility profile promises,
//! so this module defines the small, serializable shape that both the oracle
//! adapter and an author's prediction must produce. A difference in this shape
//! is a structural discrepancy; a difference in prose alone is not.

use serde::{Deserialize, Serialize};

/// The axis of a dimension specification.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Axis {
    /// The `width` specification.
    Width,
    /// The `height` specification.
    Height,
}

/// The surface form in which the author wrote a range.
///
/// The form is retained because `240 to 720` and `720` can produce equal
/// bounds but are different source constructs. `Approximate` is recovered from
/// the original text because Galen rewrites `~ n` into an ordinary inclusive
/// range before the harness sees it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum RangeForm {
    /// A single value, stored as two equal inclusive bounds.
    Exact,
    /// `lower to upper`.
    Between,
    /// `> lower`.
    GreaterThan,
    /// `>= lower`.
    GreaterThanOrEquals,
    /// `< upper`.
    LessThan,
    /// `<= upper`.
    LessThanOrEquals,
    /// `~ value`, rewritten by Galen into `value - d to value + d`.
    Approximate,
}

/// The unit of a dimension.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Unit {
    /// Whole CSS pixels, the only unit this profile slice records.
    CssPx,
}

/// One bound of a dimension range.
///
/// `value` is the decimal text Galen prints for the bound, and `precision`
/// records how many fractional digits it carries. A value such as `"720"` with
/// precision 0 denotes the integer 720; `"4.5"` with precision 1 denotes 45
/// tenths. Keeping both fields avoids lossy conversion in the record.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Bound {
    /// Decimal text, with no exponent and no thousands separator.
    pub(crate) value: String,
    /// Number of fractional digits in `value`.
    pub(crate) precision: u32,
    /// Whether the comparison includes the boundary value.
    pub(crate) inclusive: bool,
}

impl Bound {
    /// Creates a bound from its recorded parts.
    #[must_use]
    pub(crate) const fn new(value: String, precision: u32, inclusive: bool) -> Self {
        Self {
            value,
            precision,
            inclusive,
        }
    }

    /// Reports whether the bound can be evaluated by the integer reference
    /// model.
    #[must_use]
    pub(crate) const fn is_integer(&self) -> bool { self.precision == 0 }

    /// Returns the bound's integer value when it has no fractional part.
    #[must_use]
    pub(crate) fn integer_value(&self) -> Option<i64> {
        if self.is_integer() {
            self.value.parse().ok()
        } else {
            None
        }
    }
}

/// A dimension range as Galen parsed it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct RangeStructure {
    /// The source form the author wrote.
    pub(crate) form: RangeForm,
    /// The measurement unit.
    pub(crate) unit: Unit,
    /// The lower bound, when the form has one.
    pub(crate) lower: Option<Bound>,
    /// The upper bound, when the form has one.
    pub(crate) upper: Option<Bound>,
}

/// A locator declared in an `@objects` block.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct ObjectLocator {
    /// The object name.
    pub(crate) name: String,
    /// The Galen locator type, such as `css`.
    pub(crate) locator_type: String,
    /// The locator text as written.
    pub(crate) locator_value: String,
}

/// One object's specifications within a page section.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct ObjectStructure {
    /// The object name.
    pub(crate) name: String,
    /// Specifications in source order.
    pub(crate) specs: Vec<NormalizedStructure>,
}

/// One named page section.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct SectionStructure {
    /// The section name without its `=` decoration.
    pub(crate) name: String,
    /// Objects declared in this section, in source order.
    pub(crate) objects: Vec<ObjectStructure>,
    /// Nested sections, in source order.
    pub(crate) sections: Vec<Self>,
}

/// A whole page specification reduced to its declared structure.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct PageStructure {
    /// Object declarations sorted by name, so map ordering cannot differ.
    pub(crate) objects: Vec<ObjectLocator>,
    /// Root sections in source order.
    pub(crate) sections: Vec<SectionStructure>,
}

/// The normalized meaning of one specification source.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub(crate) enum NormalizedStructure {
    /// A `width` specification.
    Width(RangeStructure),
    /// A `height` specification.
    Height(RangeStructure),
    /// A `visible` specification.
    Visible,
    /// A whole page specification.
    Page(PageStructure),
}

impl NormalizedStructure {
    /// Returns the axis when this structure is a dimension.
    #[must_use]
    pub(crate) const fn axis(&self) -> Option<Axis> {
        match self {
            Self::Width(_) => Some(Axis::Width),
            Self::Height(_) => Some(Axis::Height),
            Self::Visible | Self::Page(_) => None,
        }
    }

    /// Returns the range when this structure is a dimension.
    #[must_use]
    pub(crate) const fn range(&self) -> Option<&RangeStructure> {
        match self {
            Self::Width(range) | Self::Height(range) => Some(range),
            Self::Visible | Self::Page(_) => None,
        }
    }
}
