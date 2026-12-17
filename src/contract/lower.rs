//! Semantic lowering from the structural tree to the typed contract.
//!
//! Lowering is where the profile's one-object, one-section, one-assertion
//! admission is enforced. It also makes the reversed-bound distinction: Galen
//! parses `width 720 to 240 px`, but this profile refuses to construct an
//! interval and reports a located error instead.

use std::collections::BTreeMap;

use super::{
    Contract,
    ContractError,
    CssSelector,
    ObjectName,
    Profile,
    SectionName,
    Span,
    WidthForm,
    dimension::{self, Parsed},
    page::{LocatedBlock, LocatedObject, LocatedPage, LocatedPredicate, LocatedSection},
    parse_bound,
};
use crate::width::WidthRange;

pub(crate) fn lower(profile: Profile, page: &LocatedPage) -> Result<Contract, ContractError> {
    let object = single_object(page)?;
    validate_object_name(object)?;
    validate_locator(object)?;
    let section = single_section(page)?;
    let block = single_block(section)?;
    if block.name != object.name {
        return Err(ContractError::UnknownObject {
            line: block.line,
            span: block.name_span,
            name: block.name.clone(),
        });
    }
    let predicate = single_predicate(block)?;
    let (width, form, lower_span, upper_span) = width_range(predicate)?;
    let rule_span = predicate.span;
    Ok(Contract {
        profile,
        object: ObjectName::new(object.name.clone(), object.name_span),
        section: SectionName::new(section.name.clone(), section.span),
        selector: CssSelector::new(object.selector.clone(), object.selector_span),
        width,
        form,
        rule: rule_span,
        rule_line: predicate.line,
        lower: lower_span,
        upper: upper_span,
    })
}

fn single_object(page: &LocatedPage) -> Result<&LocatedObject, ContractError> {
    let objects = &page.objects;
    if objects.is_empty() {
        // The declaration was expected directly after `@objects`, so the header
        // gives the real position even when blank lines precede it.
        return Err(no_assertions(
            page.header_line,
            page.header_end,
            "an object declaration",
        ));
    }
    let mut seen = BTreeMap::new();
    for object in objects {
        if seen.insert(object.name.as_str(), object).is_some() {
            return Err(ContractError::DuplicateObject {
                line: object.line,
                span: object.name_span,
                name: object.name.clone(),
            });
        }
    }
    exactly_one(
        objects,
        |second| {
            unsupported(
                second.line,
                second.name_span,
                "more than one object declaration",
            )
        },
        || no_assertions(page.header_line, page.header_end, "an object declaration"),
    )
}

/// Rejects object names that are Galen syntax rather than page objects.
///
/// The structural parser accepts any single token as a name, so a special form
/// such as `check!` would otherwise be lowered and bound as if it named a real
/// element. Only an ordinary identifier is admitted.
fn validate_object_name(object: &LocatedObject) -> Result<(), ContractError> {
    if is_object_name(&object.name) {
        return Ok(());
    }
    Err(unsupported(
        object.line,
        object.name_span,
        "object names other than one identifier",
    ))
}

/// Reports whether a name is an ordinary object identifier.
fn is_object_name(name: &str) -> bool {
    let mut characters = name.chars();
    let Some(first) = characters.next() else {
        return false;
    };
    (first.is_alphabetic() || first == '_')
        && characters.all(|character| character.is_alphanumeric() || matches!(character, '-' | '_'))
}

fn validate_locator(object: &LocatedObject) -> Result<(), ContractError> {
    if object.locator_type != "css" {
        return Err(unsupported(
            object.line,
            object.selector_span,
            "locator types other than css",
        ));
    }
    if !is_single_id(&object.selector) {
        return Err(unsupported(
            object.line,
            object.selector_span,
            "CSS selectors other than one id",
        ));
    }
    Ok(())
}

/// Reports whether a selector is one CSS id.
///
/// CSS admits a leading hyphen only when a name-start character or a second
/// hyphen follows, so `#-checkout` and `#--x` are valid ids while `#-1`, `#-`,
/// `#123` and anything after the id itself stay rejected.
fn is_single_id(selector: &str) -> bool {
    let Some(rest) = selector.strip_prefix('#').filter(|rest| !rest.is_empty()) else {
        return false;
    };
    let is_name_start = |character: char| character.is_alphabetic() || character == '_';
    let is_rest = |character: char| character.is_alphanumeric() || matches!(character, '-' | '_');
    let characters: Vec<char> = rest.chars().collect();
    let header_len = if characters.first() == Some(&'-') {
        match characters.get(1) {
            // A leading hyphen needs a name-start character or a second hyphen.
            Some('-') => 2,
            Some(&next) if is_name_start(next) => 2,
            _ => return false,
        }
    } else if characters.first().copied().is_some_and(is_name_start) {
        1
    } else {
        return false;
    };
    characters
        .get(header_len..)
        .is_some_and(|tail| tail.iter().copied().all(is_rest))
}

fn exactly_one<T>(
    items: &[T],
    duplicate: impl FnOnce(&T) -> ContractError,
    missing: impl FnOnce() -> ContractError,
) -> Result<&T, ContractError> {
    if let Some(second) = items.get(1) {
        return Err(duplicate(second));
    }
    items.first().ok_or_else(missing)
}

fn single_section(page: &LocatedPage) -> Result<&LocatedSection, ContractError> {
    exactly_one(
        &page.sections,
        |second| unsupported(second.line, second.span, "more than one section"),
        // The section was expected after the `@objects` block, which ends at the
        // last source line; a fixed line 1 would misreport a blank first line.
        || no_assertions(page.end_line, page.end_span, "a named section"),
    )
}

fn single_block(section: &LocatedSection) -> Result<&LocatedBlock, ContractError> {
    exactly_one(
        &section.blocks,
        |second| {
            unsupported(
                second.line,
                second.name_span,
                "more than one object block in a section",
            )
        },
        || no_assertions(section.line, section.span, "an object block in the section"),
    )
}

fn single_predicate(block: &LocatedBlock) -> Result<&LocatedPredicate, ContractError> {
    exactly_one(
        &block.predicates,
        |second| {
            unsupported(
                second.line,
                second.span,
                "more than one assertion in an object block",
            )
        },
        || {
            no_assertions(
                block.line,
                block.name_span,
                "an assertion in the object block",
            )
        },
    )
}

fn width_range(
    predicate: &LocatedPredicate,
) -> Result<(WidthRange, WidthForm, Span, Span), ContractError> {
    let parsed = dimension::parse(&predicate.text).map_err(|failure| ContractError::Syntax {
        line: predicate.line,
        span: absolute(predicate.span, failure.range),
        message: failure.message,
    })?;
    let admitted = match parsed {
        Parsed::Admitted(admitted) => admitted,
        Parsed::Unsupported(feature) => {
            return Err(unsupported(predicate.line, predicate.span, feature));
        }
    };
    let lower_span = absolute(predicate.span, admitted.lower_range);
    let lower = parse_bound(admitted.lower, lower_span, predicate.line)?;
    let form = if admitted.upper.is_some() {
        WidthForm::Between
    } else {
        WidthForm::Exact
    };
    let upper = match admitted.upper.zip(admitted.upper_range) {
        Some((digits, range)) => {
            let span = absolute(predicate.span, range);
            (parse_bound(digits, span, predicate.line)?, span)
        }
        None => (lower, lower_span),
    };
    let width = WidthRange::new(lower, upper.0).ok_or(ContractError::ReversedBounds {
        line: predicate.line,
        span: predicate.span,
    })?;
    Ok((width, form, lower_span, upper.1))
}

const fn absolute(base: Span, range: std::ops::Range<usize>) -> Span {
    Span::ordered(base.start() + range.start, base.start() + range.end)
}

pub(crate) fn no_assertions(line: u32, span: Span, message: &str) -> ContractError {
    ContractError::NoAssertions {
        line,
        span,
        message: message.to_owned(),
    }
}

fn unsupported(line: u32, span: Span, feature: &str) -> ContractError {
    ContractError::UnsupportedFeature {
        line,
        span,
        feature: feature.to_owned(),
    }
}
