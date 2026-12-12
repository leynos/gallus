//! The Chumsky parser for one expanded dimension predicate.
//!
//! The admitted grammar is one `width` predicate with whole-pixel bounds:
//! `width L to U px` or `width L px`. Parsing consumes the whole token stream.
//! Recognized Galen forms outside the profile (height, visible, comparisons,
//! approximation, fractions, percentages) are reported as unsupported rather
//! than as syntax errors, because the profile claim must distinguish what it
//! has not implemented from what it cannot read at all.

use std::ops::Range;

use chumsky::{
    Parser,
    input::{Stream, ValueInput},
    prelude::*,
};

use super::lexer::{self, SpannedToken, Token};

/// A syntactically admitted dimension and the spans of its bound digits.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Admitted<'a> {
    /// The lower bound digits.
    pub(crate) lower: &'a str,
    /// The upper bound digits; absent for a singleton.
    pub(crate) upper: Option<&'a str>,
    /// The lower bound's byte range within the predicate line.
    pub(crate) lower_range: Range<usize>,
    /// The upper bound's byte range within the predicate line.
    pub(crate) upper_range: Option<Range<usize>>,
}

/// What the dimension parser concluded.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Parsed<'a> {
    /// The profile admits the predicate.
    Admitted(Admitted<'a>),
    /// Galen recognizes the form but this profile does not implement it.
    Unsupported(&'static str),
}

/// A syntax failure with the byte range that caused it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Failure {
    /// The offending byte range within the predicate line.
    pub(crate) range: Range<usize>,
    /// A bounded diagnostic.
    pub(crate) message: String,
}

/// Parses one predicate line.
pub(crate) fn parse(line: &str) -> Result<Parsed<'_>, Failure> {
    let tokens = lexer::tokenize(line);
    if let Some(feature) = recognized_unsupported(&tokens)? {
        return Ok(Parsed::Unsupported(feature));
    }
    let integer_ranges = integer_ranges(&tokens);
    let (lower, upper) = admitted(&tokens)?;
    let lower_range = integer_ranges.first().cloned().ok_or_else(|| Failure {
        range: 0..line.len(),
        message: "the width predicate has no lower bound".to_owned(),
    })?;
    Ok(Parsed::Admitted(Admitted {
        lower,
        upper,
        lower_range,
        upper_range: integer_ranges.get(1).cloned(),
    }))
}

/// Returns the recognized unsupported feature, a syntax failure, or `None`.
fn recognized_unsupported(tokens: &[SpannedToken<'_>]) -> Result<Option<&'static str>, Failure> {
    let Some((first, span)) = tokens.first() else {
        return Err(Failure {
            range: 0..0,
            message: "empty predicate".to_owned(),
        });
    };
    match first {
        Token::Height => return Ok(Some("height specifications")),
        Token::Visible => return Ok(Some("visible specifications")),
        Token::Width => {}
        _ => {
            return Err(Failure {
                range: span.clone(),
                message: "the specification must start with width".to_owned(),
            });
        }
    }
    if let Some((_token, error_span)) = tokens
        .iter()
        .find(|(token, _)| matches!(token, Token::Error))
    {
        return Err(Failure {
            range: error_span.clone(),
            message: "unknown text in the width predicate".to_owned(),
        });
    }
    for (token, _span) in tokens {
        if let Some(feature) = unsupported_feature(token) {
            return Ok(Some(feature));
        }
    }
    Ok(None)
}

const fn unsupported_feature(token: &Token<'_>) -> Option<&'static str> {
    match token {
        Token::Decimal(_) => Some("fractional bounds"),
        Token::Percent => Some("percentage ranges"),
        Token::Approximate => Some("approximate ranges"),
        Token::GreaterOrEqual | Token::LessOrEqual | Token::Greater | Token::Less => {
            Some("comparison ranges")
        }
        _ => None,
    }
}

fn integer_ranges(tokens: &[SpannedToken<'_>]) -> Vec<Range<usize>> {
    tokens
        .iter()
        .filter(|(token, _)| matches!(token, Token::Integer(_)))
        .map(|(_, span)| span.clone())
        .collect()
}

fn admitted<'a>(tokens: &[SpannedToken<'a>]) -> Result<(&'a str, Option<&'a str>), Failure> {
    let spanned: Vec<(Token<'a>, SimpleSpan)> = tokens
        .iter()
        .map(|(token, span)| (token.clone(), SimpleSpan::from(span.clone())))
        .collect();
    let end = spanned.last().map_or(0, |(_, span)| span.end);
    let stream = Stream::from_iter(spanned).map((end..end).into(), |(token, span)| (token, span));
    match parser().parse(stream).into_result() {
        Ok(value) => Ok(value),
        Err(errors) => {
            let first = errors.first();
            let range = first.map_or(0..end, |error| {
                let span = error.span();
                span.start..span.end
            });
            let message = first.map_or_else(
                || "the width predicate is not in the admitted grammar".to_owned(),
                ToString::to_string,
            );
            Err(Failure { range, message })
        }
    }
}

fn parser<'a, I>() -> impl Parser<'a, I, (&'a str, Option<&'a str>), extra::Err<Rich<'a, Token<'a>>>>
where
    I: ValueInput<'a, Token = Token<'a>, Span = SimpleSpan>,
{
    let integer = select! { Token::Integer(value) => value };
    let required_space = just(Token::Space).repeated().at_least(1).ignored();
    let optional_space = just(Token::Space).repeated().ignored();
    let unit = optional_space.clone().ignore_then(just(Token::Px));
    let between = required_space
        .clone()
        .ignore_then(just(Token::To))
        .ignore_then(required_space.clone())
        .ignore_then(integer)
        .then_ignore(unit.clone())
        .map(Some);
    let exact = unit.to(None::<&'a str>);
    let tail = choice((between, exact));
    just(Token::Width)
        .ignore_then(required_space)
        .ignore_then(integer)
        .then(tail)
        .then_ignore(end())
}
