//! Logos tokens for one expanded predicate line.
//!
//! The lexer keeps whitespace as a token because word boundaries are part of
//! the admitted grammar: `width240px` must not read as `width 240 px`. Unknown
//! text becomes an `Error` token so the parser can report one located syntax
//! error instead of panicking inside the lexer.

use std::{fmt, ops::Range};

use logos::Logos;

/// One token of a predicate line.
#[derive(Logos, Debug, Clone, PartialEq, Eq)]
pub(crate) enum Token<'a> {
    /// Unknown text.
    Error,
    /// The `width` keyword.
    #[token("width")]
    Width,
    /// The `height` keyword.
    #[token("height")]
    Height,
    /// The `visible` keyword.
    #[token("visible")]
    Visible,
    /// The `to` range separator.
    #[token("to")]
    To,
    /// The CSS pixel unit.
    #[token("px")]
    Px,
    /// A percentage sign.
    #[token("%")]
    Percent,
    /// `>=`.
    #[token(">=")]
    GreaterOrEqual,
    /// `<=`.
    #[token("<=")]
    LessOrEqual,
    /// `>`.
    #[token(">")]
    Greater,
    /// `<`.
    #[token("<")]
    Less,
    /// `~`.
    #[token("~")]
    Approximate,
    /// A decimal number such as `240.5`.
    #[regex(r"[0-9]+\.[0-9]+")]
    Decimal(&'a str),
    /// An unsigned integer.
    #[regex(r"[0-9]+")]
    Integer(&'a str),
    /// A run of spaces or tabs.
    #[regex(r"[ \t]+")]
    Space,
}

/// One token with its byte range within the line.
pub(crate) type SpannedToken<'a> = (Token<'a>, Range<usize>);

/// Tokenizes a line, mapping lexer errors to [`Token::Error`] spans.
pub(crate) fn tokenize(line: &str) -> Vec<SpannedToken<'_>> {
    Token::lexer(line)
        .spanned()
        .map(|(token, span)| (token.unwrap_or(Token::Error), span))
        .collect()
}

impl fmt::Display for Token<'_> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Error => formatter.write_str("unknown text"),
            Self::Width => formatter.write_str("width"),
            Self::Height => formatter.write_str("height"),
            Self::Visible => formatter.write_str("visible"),
            Self::To => formatter.write_str("to"),
            Self::Px => formatter.write_str("px"),
            Self::Percent => formatter.write_str("%"),
            Self::GreaterOrEqual => formatter.write_str(">="),
            Self::LessOrEqual => formatter.write_str("<="),
            Self::Greater => formatter.write_str(">"),
            Self::Less => formatter.write_str("<"),
            Self::Approximate => formatter.write_str("~"),
            Self::Decimal(value) | Self::Integer(value) => formatter.write_str(value),
            Self::Space => formatter.write_str("whitespace"),
        }
    }
}
