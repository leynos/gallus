//! Property tests for total compilation and located errors.
//!
//! The generated sources exercise arbitrary UTF-8 up to a small bound. The
//! properties assert that compilation never panics, that a located error stays
//! within the source's line count, and that an accepted contract's spans point
//! at character boundaries and agree with its rule line.

use proptest::prelude::*;

use super::Contract;

fn arbitrary_source() -> impl Strategy<Value = String> {
    prop::collection::vec(any::<char>(), 0..256)
        .prop_map(|characters| characters.into_iter().collect())
}

proptest! {
    #[test]
    fn compilation_is_total_for_arbitrary_sources(source in arbitrary_source()) {
        drop(Contract::from_galen(&source, "galen-core-v1"));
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
            prop_assert_eq!(contract.rule_line(), line);
        }
    }
}
