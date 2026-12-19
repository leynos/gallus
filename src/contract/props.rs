//! Property tests for total compilation and located errors.
//!
//! The generated sources exercise arbitrary UTF-8 up to a small bound. The
//! properties assert that compilation never panics, that a located error stays
//! within the source's line count, and that an accepted contract's spans point
//! at character boundaries and agree with its rule line.

use proptest::prelude::*;

use super::{Contract, WidthForm};

/// The names the admitted object grammar allows.
const ADMITTED_NAMES: &[&str] = &["checkout", "_checkout", "main", "a1", "box-2"];

fn arbitrary_source() -> impl Strategy<Value = String> {
    prop::collection::vec(any::<char>(), 0..256)
        .prop_map(|characters| characters.into_iter().collect())
}

/// Generates well-formed sources, so the successful-span property is exercised
/// on accepted input rather than only on the rare arbitrary source that happens
/// to compile. Arbitrary UTF-8 still drives the rejection properties.
///
/// Each sample carries the generated source, its encoded inclusive bounds, the
/// form flag, and the exact predicate text. The sample is either LF or CRLF
/// terminated, so the span property covers both line endings. The property
/// compares the compiled contract against the values the generator encoded:
/// a contract bound to the wrong range, form, line, or span text fails.
fn admitted_source() -> impl Strategy<Value = (String, u32, u32, bool, String)> {
    (
        prop::sample::select(ADMITTED_NAMES),
        prop::sample::select(ADMITTED_NAMES),
        0u32..=2_147_483_647,
        0u32..=2_147_483_647,
        any::<bool>(),
        any::<bool>(),
    )
        .prop_map(|(name, section, first, second, is_range, crlf)| {
            let (lower, upper) = (first.min(second), first.max(second));
            let (predicate, expected_upper) = if is_range {
                (format!("width {lower} to {upper} px"), upper)
            } else {
                // An exact predicate compiles as a singleton range, so its
                // expected upper bound is the lower bound.
                (format!("width {lower} px"), lower)
            };
            let separator = if crlf { "\r\n" } else { "\n" };
            let source = [
                "@objects".to_owned(),
                format!("    {name} css #{name}"),
                String::new(),
                format!("= {section} ="),
                format!("    {name}:"),
                format!("        {predicate}"),
                String::new(),
            ]
            .join(separator);
            (source, lower, expected_upper, is_range, predicate)
        })
}

proptest! {
    #[test]
    fn compilation_is_total_for_arbitrary_sources(source in arbitrary_source()) {
        drop(Contract::from_galen(&source, "galen-core-v1"));
    }

    #[test]
    fn admitted_sources_compile_with_consistent_spans(
        (source, lower, upper, is_range, predicate) in admitted_source()
    ) {
        let contract = Contract::from_galen(&source, "galen-core-v1")
            .expect("a generated admitted source must compile");
        let span = contract.rule_span();
        // The generator always places the predicate on line 6; asserting that
        // constant here is independent of the compiled span, so a
        // self-consistent but incorrect span cannot satisfy this check.
        prop_assert_eq!(
            contract.rule_line(),
            6,
            "the generated predicate is on line 6"
        );
        prop_assert_eq!(
            span.text(&source),
            Some(predicate.as_str()),
            "the rule span must cover exactly the generated predicate text"
        );
        prop_assert!(span.end() <= source.len(), "rule span exceeds source length");
        let prefix = source.get(..span.start()).unwrap_or("");
        let line = u32::try_from(prefix.matches('\n').count() + 1).unwrap_or(u32::MAX);
        prop_assert_eq!(contract.rule_line(), line, "the prefix-derived line must agree");
        // The compiled contract must match the range and form the generator
        // encoded, so a contract bound to the wrong shape fails this property.
        let expected_form = if is_range { WidthForm::Between } else { WidthForm::Exact };
        prop_assert_eq!(
            contract.form(),
            expected_form,
            "the compiled form must match the generated syntax"
        );
        prop_assert_eq!(
            contract.width().lower().get(),
            lower,
            "the compiled lower bound must match the generated one"
        );
        prop_assert_eq!(
            contract.width().upper().get(),
            upper,
            "the compiled upper bound must match the generated one"
        );
    }

    #[test]
    fn located_errors_stay_within_the_source_lines(source in arbitrary_source()) {
        if let Err(error) = Contract::from_galen(&source, "galen-core-v1") {
            if let Some(line) = error.line() {
                let available = u32::try_from(source.lines().count().max(1))
                    .unwrap_or(u32::MAX);
                prop_assert!(line >= 1 && line <= available, "line {line} outside 1..={available}");
            }
            if let Some(span) = error.span() {
                prop_assert!(span.end() <= source.len(), "span {span} exceeds source length");
            }
        }
    }

    #[test]
    fn accepted_spans_and_lines_agree(source in arbitrary_source()) {
        if let Ok(contract) = Contract::from_galen(&source, "galen-core-v1") {
            let span = contract.rule_span();
            prop_assert!(contract.rule_span().text(&source).is_some(), "rule span is not on a character boundary");
            prop_assert!(span.end() <= source.len(), "rule span exceeds source length");
            let prefix = source.get(..span.start()).unwrap_or("");
            let line = u32::try_from(prefix.matches('\n').count() + 1).unwrap_or(u32::MAX);
            prop_assert_eq!(contract.rule_line(), line, "the prefix-derived line must agree");
        }
    }
}
