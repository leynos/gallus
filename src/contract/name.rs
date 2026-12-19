//! Admission of literal object names in the Galen page grammar.
//!
//! The profile admits one ordinary identifier. A wildcard name such as
//! `item-*` expands to indexed objects in Galen and is a recognized but
//! unsupported form; any other punctuation such as `check!` is a malformed
//! name and is reported as a syntax error.

use super::{ContractError, Span};

/// Validates a literal object name at a located position.
///
/// # Parameters
///
/// - `name`: the literal object name parsed from a declaration or block.
/// - `line`: the one-based source line.
/// - `span`: the name's byte span.
///
/// # Returns
///
/// `Ok(())` for an ordinary identifier, or the located syntax or
/// unsupported-feature error for a malformed or wildcard name.
pub(crate) fn validate_object_name(name: &str, line: u32, span: Span) -> Result<(), ContractError> {
    if is_object_name(name) {
        return Ok(());
    }
    if is_wildcard_name(name) {
        return Err(ContractError::UnsupportedFeature {
            line,
            span,
            feature: "wildcard object names".to_owned(),
        });
    }
    Err(ContractError::Syntax {
        line,
        span,
        message: format!("malformed object name {name:?}"),
    })
}

/// Reports whether `name` is an ordinary identifier.
///
/// Galen's grammar accepts only ASCII letters, digits, `.`, `-` and `_`, so
/// Unicode letters such as `café` must be rejected with a located error rather
/// than compiled into a contract Galen would refuse.
fn is_object_name(name: &str) -> bool {
    let mut characters = name.chars();
    let Some(first) = characters.next() else {
        return false;
    };
    (first.is_ascii_alphabetic() || first == '_')
        && characters
            .all(|character| character.is_ascii_alphanumeric() || matches!(character, '-' | '_'))
}

/// Reports whether `name` is Galen's indexed-object wildcard form.
fn is_wildcard_name(name: &str) -> bool {
    name == "*"
        || name
            .strip_suffix('*')
            .and_then(|prefix| prefix.strip_suffix('-'))
            .is_some_and(is_object_name)
}
