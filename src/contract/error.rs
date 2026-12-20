//! Located compile failures for the admitted contract surface.
//!
//! Every failure that names a source position carries the one-based line and
//! the original byte span. Harness failures and absent answers are not
//! contract errors and never appear here.

use thiserror::Error;

use super::Span;

/// Why a contract could not be compiled.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum ContractError {
    /// The requested compatibility profile is not implemented.
    #[error("unsupported compatibility profile {profile:?}; expected \"galen-core-v1\"")]
    UnsupportedProfile {
        /// The requested profile name.
        profile: String,
    },
    /// The source exceeds the byte cap and was not tokenized.
    #[error("contract source is {actual} bytes; the limit is {limit}")]
    TooLarge {
        /// The admitted byte cap.
        limit: usize,
        /// The actual length.
        actual: usize,
    },
    /// The source is not valid in the admitted grammar.
    #[error("syntax error on line {line} at {span}: {message}")]
    Syntax {
        /// The one-based source line.
        line: u32,
        /// The offending byte span.
        span: Span,
        /// A bounded diagnostic.
        message: String,
    },
    /// The source uses a form recognized but not implemented by the profile.
    #[error("unsupported feature on line {line} at {span}: {feature}")]
    UnsupportedFeature {
        /// The one-based source line.
        line: u32,
        /// The feature's byte span.
        span: Span,
        /// The recognized feature.
        feature: String,
    },
    /// A predicate references an object that was not declared.
    #[error("object {name:?} on line {line} was not declared in @objects")]
    UnknownObject {
        /// The one-based source line.
        line: u32,
        /// The reference span.
        span: Span,
        /// The undeclared name.
        name: String,
    },
    /// The same object name is declared twice.
    #[error("object {name:?} is declared twice; the second declaration is on line {line}")]
    DuplicateObject {
        /// The one-based source line.
        line: u32,
        /// The second declaration's span.
        span: Span,
        /// The duplicated name.
        name: String,
    },
    /// A valid source selects no admitted assertion at a located position.
    #[error("the source selects no width assertion at line {line}: {message}")]
    NoAssertions {
        /// The one-based source line where the assertion was expected.
        line: u32,
        /// The byte span where the assertion was expected.
        span: Span,
        /// What the parser expected to find.
        message: String,
    },
    /// Galen parses reversed bounds; this profile does not evaluate them.
    #[error(
        "the width range on line {line} is reversed; the lower bound must not exceed the upper"
    )]
    ReversedBounds {
        /// The one-based source line.
        line: u32,
        /// The rule span.
        span: Span,
    },
}

impl ContractError {
    /// Returns the source line when the error has one.
    ///
    /// # Returns
    ///
    /// The one-based line, or `None` for profile and size failures.
    #[must_use]
    pub const fn line(&self) -> Option<u32> {
        match *self {
            Self::Syntax { line, .. }
            | Self::UnsupportedFeature { line, .. }
            | Self::UnknownObject { line, .. }
            | Self::DuplicateObject { line, .. }
            | Self::ReversedBounds { line, .. }
            | Self::NoAssertions { line, .. } => Some(line),
            Self::UnsupportedProfile { .. } | Self::TooLarge { .. } => None,
        }
    }

    /// Returns the offending span when the error has one.
    ///
    /// # Returns
    ///
    /// The offending byte span, or `None` for profile and size failures.
    #[must_use]
    pub const fn span(&self) -> Option<Span> {
        match *self {
            Self::Syntax { span, .. }
            | Self::UnsupportedFeature { span, .. }
            | Self::UnknownObject { span, .. }
            | Self::DuplicateObject { span, .. }
            | Self::ReversedBounds { span, .. }
            | Self::NoAssertions { span, .. } => Some(span),
            Self::UnsupportedProfile { .. } | Self::TooLarge { .. } => None,
        }
    }
}
