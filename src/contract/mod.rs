//! Compilation of the admitted `galen-core-v1` contract surface.
//!
//! The admitted surface is deliberately narrow: one `@objects` declaration for
//! one CSS ID selector, one named section, one object block, and one absolute
//! inclusive integer `width` range in CSS pixels. Everything else is either a
//! located syntax error or a recognized unsupported feature. Compilation
//! consumes the whole source; a recovered partial tree is never lowered.
//!
//! ```rust
//! use gallus::contract::Contract;
//!
//! let source = "@objects\n    checkout css #checkout\n\n= Checkout =\n    checkout:\n        \
//!               width 240 to 720 px\n";
//! let contract = Contract::from_galen(source, "galen-core-v1")?;
//! assert_eq!(contract.object().as_str(), "checkout");
//! assert_eq!(contract.section().as_str(), "Checkout");
//! assert_eq!(contract.selector().as_str(), "#checkout");
//! assert_eq!(contract.width().lower().get(), 240);
//! assert_eq!(contract.width().upper().get(), 720);
//! assert_eq!(
//!     contract.rule_span().text(source),
//!     Some("width 240 to 720 px")
//! );
//! # Ok::<(), gallus::contract::ContractError>(())
//! ```
//!
//! A reversed range is valid Galen syntax but outside this profile's semantic
//! domain: Galen parses `width 720 to 240 px`, while Gallus refuses to
//! evaluate it. The conformance corpus records that distinction.

mod dimension;
mod error;
mod ir;
mod lexer;
mod lower;
mod page;
#[cfg(test)]
mod width_parse;

pub use error::ContractError;
pub use ir::{Axis, CssSelector, ObjectName, SectionName, Span, Unit, WidthForm};

use crate::width::{CssPixels, WidthRange};

/// The largest accepted contract source in bytes.
pub const MAX_SOURCE_BYTES: usize = 64 * 1024;

/// The compatibility profile this compiler implements.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Profile {
    /// Ordinary CSS ID objects, named sections and absolute integer widths.
    GalenCoreV1,
}

impl Profile {
    /// Resolves a profile name.
    #[must_use]
    pub fn from_name(name: &str) -> Option<Self> {
        if name == "galen-core-v1" {
            Some(Self::GalenCoreV1)
        } else {
            None
        }
    }

    /// Returns the profile name.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::GalenCoreV1 => "galen-core-v1",
        }
    }
}

/// A compiled width contract.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Contract {
    profile: Profile,
    object: ObjectName,
    section: SectionName,
    selector: CssSelector,
    width: WidthRange,
    form: WidthForm,
    rule: Span,
    rule_line: u32,
    lower: Span,
    upper: Span,
}

impl Contract {
    /// Compiles one source under the named profile.
    ///
    /// # Errors
    ///
    /// Returns [`ContractError::UnsupportedProfile`] for an unknown profile,
    /// [`ContractError::TooLarge`] before tokenization when the source exceeds
    /// [`MAX_SOURCE_BYTES`], and a located syntax, unsupported-feature,
    /// duplicate, unknown-object, reversed-bound or empty-selection error when
    /// the source is outside the admitted surface.
    pub fn from_galen(source: &str, profile: &str) -> Result<Self, ContractError> {
        let resolved =
            Profile::from_name(profile).ok_or_else(|| ContractError::UnsupportedProfile {
                profile: profile.to_owned(),
            })?;
        if source.len() > MAX_SOURCE_BYTES {
            return Err(ContractError::TooLarge {
                limit: MAX_SOURCE_BYTES,
                actual: source.len(),
            });
        }
        let page = page::parse(source)?;
        lower::lower(resolved, &page)
    }

    /// Returns the profile that compiled this contract.
    #[must_use]
    pub const fn profile(&self) -> Profile { self.profile }

    /// Returns the object name.
    #[must_use]
    pub const fn object(&self) -> &ObjectName { &self.object }

    /// Returns the section name.
    #[must_use]
    pub const fn section(&self) -> &SectionName { &self.section }

    /// Returns the CSS ID selector.
    #[must_use]
    pub const fn selector(&self) -> &CssSelector { &self.selector }

    /// Returns the admitted width interval.
    #[must_use]
    pub const fn width(&self) -> WidthRange { self.width }

    /// Returns the source form of the width range.
    #[must_use]
    pub const fn form(&self) -> WidthForm { self.form }

    /// Returns the axis. Only width is admitted in this profile.
    #[must_use]
    pub const fn axis(&self) -> Axis { Axis::Width }

    /// Returns the unit. Only whole CSS pixels are admitted.
    #[must_use]
    pub const fn unit(&self) -> Unit { Unit::CssPx }

    /// Returns the precision of both bounds. Only zero is admitted.
    #[must_use]
    pub const fn precision(&self) -> u32 { 0 }

    /// Reports whether the lower bound is inclusive. It always is here.
    #[must_use]
    pub const fn is_lower_inclusive(&self) -> bool { true }

    /// Reports whether the upper bound is inclusive. It always is here.
    #[must_use]
    pub const fn is_upper_inclusive(&self) -> bool { true }

    /// Returns the span of the width rule text.
    #[must_use]
    pub const fn rule_span(&self) -> Span { self.rule }

    /// Returns the one-based line of the width rule.
    #[must_use]
    pub const fn rule_line(&self) -> u32 { self.rule_line }

    /// Returns the span of the lower bound digits.
    #[must_use]
    pub const fn lower_span(&self) -> Span { self.lower }

    /// Returns the span of the upper bound digits.
    #[must_use]
    pub const fn upper_span(&self) -> Span { self.upper }
}

/// Compiles one expanded width predicate line for evaluation.
///
/// This is the line-mode entry point used when a caller already holds a
/// compiled page and asks the production classifier about one predicate. It
/// applies the same admission and bound rules as whole-page compilation.
///
/// # Errors
///
/// Returns a located syntax error, an [`ContractError::UnsupportedFeature`] for
/// a recognized form outside the profile, or
/// [`ContractError::ReversedBounds`] for an ordered violation.
pub fn compile_width_predicate(line: &str) -> Result<WidthRange, ContractError> {
    let whole = Span::ordered(0, line.len());
    let parsed = dimension::parse(line).map_err(|failure| ContractError::Syntax {
        line: 1,
        span: Span::ordered(failure.range.start, failure.range.end),
        message: failure.message,
    })?;
    let admitted = match parsed {
        dimension::Parsed::Admitted(admitted) => admitted,
        dimension::Parsed::Unsupported(feature) => {
            return Err(ContractError::UnsupportedFeature {
                line: 1,
                span: whole,
                feature: feature.to_owned(),
            });
        }
    };
    let lower_span = Span::ordered(admitted.lower_range.start, admitted.lower_range.end);
    let lower = parse_bound(admitted.lower, lower_span, 1)?;
    let upper = match admitted.upper.zip(admitted.upper_range) {
        Some((digits, range)) => {
            let span = Span::ordered(range.start, range.end);
            parse_bound(digits, span, 1)?
        }
        None => lower,
    };
    WidthRange::new(lower, upper).ok_or(ContractError::ReversedBounds {
        line: 1,
        span: whole,
    })
}

/// Parses a bound's digits into an admitted pixel count.
pub(crate) fn parse_bound(digits: &str, span: Span, line: u32) -> Result<CssPixels, ContractError> {
    let value = digits.parse::<u32>().map_err(|_| ContractError::Syntax {
        line,
        span,
        message: format!("width bound {digits:?} is not an admitted integer"),
    })?;
    CssPixels::new(value).ok_or_else(|| ContractError::Syntax {
        line,
        span,
        message: format!(
            "width bound {value} exceeds the maximum of {}",
            crate::width::MAX_CSS_PIXELS
        ),
    })
}
