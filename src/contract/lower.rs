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
    let object = single_object(&page.objects)?;
    validate_locator(object)?;
    let section = single_section(&page.sections)?;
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

fn single_object(objects: &[LocatedObject]) -> Result<&LocatedObject, ContractError> {
    if objects.is_empty() {
        return Err(ContractError::NoAssertions);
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
    if let Some(second) = objects.get(1) {
        return Err(unsupported(
            second.line,
            second.name_span,
            "more than one object declaration",
        ));
    }
    objects.first().ok_or(ContractError::NoAssertions)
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

fn is_single_id(selector: &str) -> bool {
    let Some(rest) = selector.strip_prefix('#') else {
        return false;
    };
    let mut characters = rest.chars();
    let Some(first) = characters.next() else {
        return false;
    };
    (first.is_alphabetic() || first == '_')
        && characters.all(|character| character.is_alphanumeric() || matches!(character, '-' | '_'))
}

fn single_section(sections: &[LocatedSection]) -> Result<&LocatedSection, ContractError> {
    if sections.is_empty() {
        return Err(ContractError::NoAssertions);
    }
    if let Some(second) = sections.get(1) {
        return Err(unsupported(
            second.line,
            second.span,
            "more than one section",
        ));
    }
    sections.first().ok_or(ContractError::NoAssertions)
}

fn single_block(section: &LocatedSection) -> Result<&LocatedBlock, ContractError> {
    if section.blocks.is_empty() {
        return Err(ContractError::NoAssertions);
    }
    if let Some(second) = section.blocks.get(1) {
        return Err(unsupported(
            second.line,
            second.name_span,
            "more than one object block in a section",
        ));
    }
    section.blocks.first().ok_or(ContractError::NoAssertions)
}

fn single_predicate(block: &LocatedBlock) -> Result<&LocatedPredicate, ContractError> {
    let predicates = &block.predicates;
    if predicates.is_empty() {
        return Err(ContractError::NoAssertions);
    }
    if let Some(second) = predicates.get(1) {
        return Err(unsupported(
            second.line,
            second.span,
            "more than one assertion in an object block",
        ));
    }
    predicates.first().ok_or(ContractError::NoAssertions)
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

fn unsupported(line: u32, span: Span, feature: &str) -> ContractError {
    ContractError::UnsupportedFeature {
        line,
        span,
        feature: feature.to_owned(),
    }
}
