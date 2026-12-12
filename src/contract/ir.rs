//! Public contract intermediate representation.
//!
//! These types name the admitted source entities and their byte spans. They
//! carry no parser, file, or process state, so the compiled [`Contract`](super::Contract)
//! can be shared across sessions and threads.

use std::fmt;

/// A half-open byte interval in the original UTF-8 source.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Span {
    start: usize,
    end: usize,
}

impl Span {
    /// Builds a span, returning `None` when the interval is reversed.
    ///
    /// # Parameters
    ///
    /// - `start`: the first byte offset.
    /// - `end`: the one-past-the-end byte offset.
    ///
    /// # Returns
    ///
    /// An ordered span, or `None` when `start > end`.
    #[must_use]
    pub const fn new(start: usize, end: usize) -> Option<Self> {
        if start <= end {
            Some(Self { start, end })
        } else {
            None
        }
    }

    /// Builds a span from parts already known to be ordered.
    pub(crate) const fn ordered(start: usize, end: usize) -> Self { Self { start, end } }

    /// Returns the first byte offset.
    ///
    /// # Returns
    ///
    /// The span's start offset.
    #[must_use]
    pub const fn start(self) -> usize { self.start }

    /// Returns the one-past-the-end byte offset.
    ///
    /// # Returns
    ///
    /// The span's exclusive end offset.
    #[must_use]
    pub const fn end(self) -> usize { self.end }

    /// Returns the covered text when the span lies on character boundaries.
    ///
    /// # Parameters
    ///
    /// - `source`: the original UTF-8 source the span indexes.
    ///
    /// # Returns
    ///
    /// The covered text, or `None` when an endpoint is out of bounds or not on
    /// a character boundary.
    #[must_use]
    pub fn text(self, source: &str) -> Option<&str> { source.get(self.start..self.end) }
}

impl fmt::Display for Span {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}..{}", self.start, self.end)
    }
}

/// The axis of the admitted dimension predicate.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Axis {
    /// The `width` axis.
    Width,
}

impl Axis {
    /// Returns the axis name.
    ///
    /// # Returns
    ///
    /// The Galen axis name.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Width => "width",
        }
    }
}

/// The unit of the admitted dimension predicate.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Unit {
    /// Whole CSS pixels.
    CssPx,
}

impl Unit {
    /// Returns the unit name used in diagnostics.
    ///
    /// # Returns
    ///
    /// The diagnostic unit name.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::CssPx => "css_px",
        }
    }
}

/// The source form of an admitted width range.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WidthForm {
    /// A singleton written as one value, such as `width 240 px`.
    Exact,
    /// A `lower to upper` range.
    Between,
}

impl WidthForm {
    /// Returns the Galen structure name for the form.
    ///
    /// # Returns
    ///
    /// The Galen specification structure name.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Exact => "exact",
            Self::Between => "between",
        }
    }
}

/// A shared object name and its declaration span.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ObjectName {
    name: String,
    span: Span,
}

impl ObjectName {
    pub(crate) const fn new(name: String, span: Span) -> Self { Self { name, span } }

    /// Returns the name.
    ///
    /// # Returns
    ///
    /// The declared object name.
    #[must_use]
    pub fn as_str(&self) -> &str { &self.name }

    /// Returns the declaration span.
    ///
    /// # Returns
    ///
    /// The object's declaration byte span.
    #[must_use]
    pub const fn span(&self) -> Span { self.span }
}

/// A named page section.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SectionName {
    name: String,
    span: Span,
}

impl SectionName {
    pub(crate) const fn new(name: String, span: Span) -> Self { Self { name, span } }

    /// Returns the section name without its `=` decoration.
    ///
    /// # Returns
    ///
    /// The plain section name.
    #[must_use]
    pub fn as_str(&self) -> &str { &self.name }

    /// Returns the section header span.
    ///
    /// # Returns
    ///
    /// The section's header byte span.
    #[must_use]
    pub const fn span(&self) -> Span { self.span }
}

/// A single CSS ID selector kept as a lexical island.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CssSelector {
    selector: String,
    span: Span,
}

impl CssSelector {
    pub(crate) const fn new(selector: String, span: Span) -> Self { Self { selector, span } }

    /// Returns the selector text, including its leading `#`.
    ///
    /// # Returns
    ///
    /// The admitted CSS ID selector.
    #[must_use]
    pub fn as_str(&self) -> &str { &self.selector }

    /// Returns the selector's source span.
    ///
    /// # Returns
    ///
    /// The selector's byte span.
    #[must_use]
    pub const fn span(&self) -> Span { self.span }
}

impl fmt::Display for CssSelector {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.selector)
    }
}
