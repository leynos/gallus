//! Unit tests for contract compilation.
//!
//! The rows exercise the admitted source, alternate names and bounds, line
//! endings, multibyte error offsets, the byte cap, trailing input, malformed
//! indentation, unsupported Galen forms, unknown and duplicate references, and
//! reversed or overflowing bounds. Each rejection asserts the located line and,
//! where the parser knows one, the span.

use rstest::rstest;

use super::{Contract, ContractError, MAX_SOURCE_BYTES, compile_width_predicate};
use crate::width::MAX_CSS_PIXELS;

const CENTRAL: &str =
    "@objects\n    checkout css #checkout\n\n= Checkout =\n    checkout:\n        width 240 to \
     720 px\n";

fn compile(source: &str) -> Result<Contract, ContractError> {
    Contract::from_galen(source, "galen-core-v1")
}

fn rejected(source: &str) -> ContractError {
    match compile(source) {
        Ok(contract) => panic!("the source should be rejected, got {contract:?}"),
        Err(error) => error,
    }
}

#[test]
fn the_central_source_compiles_with_exact_spans() {
    let contract = compile(CENTRAL).expect("the central source should compile");
    assert_eq!(contract.object().as_str(), "checkout", "the object name");
    assert_eq!(contract.section().as_str(), "Checkout", "the section name");
    assert_eq!(contract.selector().as_str(), "#checkout", "the selector");
    assert_eq!(contract.width().lower().get(), 240, "the lower bound");
    assert_eq!(contract.width().upper().get(), 720, "the upper bound");
    assert_eq!(
        contract.rule_span().text(CENTRAL),
        Some("width 240 to 720 px"),
        "the rule span must slice the exact predicate text"
    );
    assert_eq!(
        contract.lower_span().text(CENTRAL),
        Some("240"),
        "the lower span must slice the exact digits"
    );
    assert_eq!(
        contract.upper_span().text(CENTRAL),
        Some("720"),
        "the upper span must slice the exact digits"
    );
}

#[rstest]
#[case("box", "#panel", "Panel", "width 0 px")]
#[case("checkout", "#checkout", "Checkout", "width 0 to 2147483647 px")]
#[case("main", "#main", "Main section", "width 720px")]
fn alternate_names_and_bounds_compile(
    #[case] object: &str,
    #[case] selector: &str,
    #[case] section: &str,
    #[case] predicate: &str,
) {
    let source = format!(
        "@objects\n    {object} css {selector}\n\n= {section} =\n    {object}:\n        \
         {predicate}\n"
    );
    let contract = compile(&source).expect("the alternate source should compile");
    assert_eq!(contract.object().as_str(), object, "the object name");
    assert_eq!(contract.selector().as_str(), selector, "the selector");
    assert_eq!(contract.section().as_str(), section, "the section name");
    assert_eq!(
        contract.rule_span().text(&source),
        Some(predicate),
        "the rule span must slice the alternate predicate"
    );
}

#[test]
fn crlf_sources_keep_line_numbers_and_spans() {
    let source = CENTRAL.replace('\n', "\r\n");
    let contract = compile(&source).expect("a CRLF source should compile");
    assert_eq!(
        contract.rule_span().text(&source),
        Some("width 240 to 720 px"),
        "the rule span must exclude the carriage return"
    );
    let broken = source.replace("width 240 to 720 px", "width 240 to 720 px trailing");
    let error = rejected(&broken);
    assert_eq!(error.line(), Some(6), "the trailing input is on line 6");
}

#[rstest]
#[case(
    "@objects\n    checkout css #checkout\n\n= Checkout =\n    checkout:\n        width 240 to \
     720 px trailing\n",
    6
)]
#[case(
    "@objects\n    checkout css #checkout\n\n= Checkout =\n    checkout:\n        width240px\n",
    6
)]
#[case(
    "@objects\n    checkout css #checkout\n\n= Checkout =\n      checkout:\n        width 240 to \
     720 px\n",
    5
)]
#[case(
    "@objects\n    checkout css #checkout\n\n= Checkout =\n    checkout:\n        sparkle\n",
    6
)]
#[case(
    "@objects\n    checkout css #checkout\n\n= Checkout =\n    checkout:\n        width 240 to\n",
    6
)]
#[case("@objects\n    checkout css #checkout\ntrailing garbage\n", 3)]
fn syntactically_invalid_sources_are_located(#[case] source: &str, #[case] line: u32) {
    let error = rejected(source);
    let actual = error.line().expect("the rejection should carry a line");
    assert_eq!(actual, line, "the diagnostic line for {error}");
    let span = error.span().expect("the rejection should carry a span");
    assert!(
        source.get(span.start()..span.end()).is_some(),
        "the span {span} must lie on character boundaries"
    );
}

#[rstest]
#[case(
    "@objects\n    checkout css #checkout\n\n= Checkout =\n    checkout:\n        visible\n",
    "visible"
)]
#[case(
    "@objects\n    checkout css #checkout\n\n= Checkout =\n    checkout:\n        height 40 to 80 \
     px\n",
    "height"
)]
#[case(
    "@objects\n    checkout css #checkout\n\n= Checkout =\n    checkout:\n        width >= 100 \
     px\n",
    "comparison"
)]
#[case(
    "@objects\n    checkout css #checkout\n\n= Checkout =\n    checkout:\n        width ~ 100 px\n",
    "approximate"
)]
#[case(
    "@objects\n    checkout css #checkout\n\n= Checkout =\n    checkout:\n        width 240.5 px\n",
    "fractional"
)]
#[case(
    "@objects\n    checkout css #checkout\n\n= Checkout =\n    checkout:\n        width 100 %\n",
    "percentage"
)]
#[case(
    "@objects\n    checkout css #checkout\n\n= Outer =\n    checkout:\n        width 240 to 720 \
     px\n\n    = Inner =\n        checkout:\n            width 100 px\n",
    "nested"
)]
fn unsupported_forms_are_named(#[case] source: &str, #[case] feature: &str) {
    let error = rejected(source);
    match error {
        ContractError::UnsupportedFeature {
            feature: actual, ..
        } => assert!(
            actual.contains(feature),
            "the unsupported feature {actual:?} should name {feature:?}"
        ),
        other => panic!("expected an unsupported feature naming {feature:?}, got {other:?}"),
    }
}

#[test]
fn unknown_object_references_are_rejected() {
    let source = "@objects\n    checkout css #checkout\n\n= Checkout =\n    other:\n        width \
                  240 to 720 px\n";
    let error = rejected(source);
    assert!(
        matches!(error, ContractError::UnknownObject { ref name, .. } if name == "other"),
        "an undeclared block name must be an unknown object, got {error:?}"
    );
}

#[test]
fn duplicate_object_declarations_are_rejected() {
    let source =
        "@objects\n    checkout css #first\n    checkout css #second\n\n= Checkout =\n    \
         checkout:\n        width 240 to 720 px\n";
    let error = rejected(source);
    assert!(
        matches!(error, ContractError::DuplicateObject { line: 3, ref name, .. } if name == "checkout"),
        "a repeated declaration must be a duplicate on line 3, got {error:?}"
    );
}

#[test]
fn reversed_bounds_are_a_profile_distinction() {
    let source = "@objects\n    checkout css #checkout\n\n= Checkout =\n    checkout:\n        \
                  width 720 to 240 px\n";
    let error = rejected(source);
    assert!(
        matches!(error, ContractError::ReversedBounds { line: 6, .. }),
        "Galen parses reversed bounds but this profile must reject them, got {error:?}"
    );
}

#[test]
fn bounds_above_the_maximum_are_rejected() {
    let source = "@objects\n    checkout css #checkout\n\n= Checkout =\n    checkout:\n        \
                  width 2147483648 px\n";
    let error = rejected(source);
    assert!(
        matches!(error, ContractError::Syntax { line: 6, .. }),
        "an overflowing bound must be a located syntax error, got {error:?}"
    );
    assert_eq!(
        MAX_CSS_PIXELS, 2_147_483_647,
        "the maximum bound must remain the largest signed 32-bit integer"
    );
}

#[test]
fn the_byte_cap_is_enforced_before_tokenization() {
    let mut accepted = CENTRAL.to_owned();
    let padding = MAX_SOURCE_BYTES - accepted.len();
    accepted.push_str(&"\n".repeat(padding));
    assert_eq!(
        accepted.len(),
        MAX_SOURCE_BYTES,
        "the padding reaches the cap"
    );
    assert!(
        compile(&accepted).is_ok(),
        "a source at exactly the byte cap must compile"
    );
    accepted.push('\n');
    let error = rejected(&accepted);
    assert!(
        matches!(error, ContractError::TooLarge { limit: MAX_SOURCE_BYTES, actual } if actual == MAX_SOURCE_BYTES + 1),
        "one byte over the cap must be TooLarge, got {error:?}"
    );
}

#[test]
fn multibyte_errors_keep_character_boundaries() {
    let source = "@objects\n    checkout css #checkout\n\n= Checkout =\n    checkout:\n        \
                  width 240 to 720 px é\n";
    let error = rejected(source);
    let span = error.span().expect("the rejection should carry a span");
    assert!(
        source.get(span.start()..span.end()).is_some(),
        "a multibyte error span must not split a character: {span}"
    );
    assert_eq!(error.line(), Some(6), "the multibyte error is on line 6");
}

#[rstest]
#[case("")]
#[case("\n")]
#[case("@objects\n    checkout css #checkout\n")]
#[case("@objects\n    checkout css #checkout\n\n= Checkout =\n    checkout:\n")]
fn empty_selections_are_rejected(#[case] source: &str) {
    let error = rejected(source);
    assert!(
        matches!(error, ContractError::NoAssertions { .. }),
        "a source with no width assertion must be located NoAssertions, got {error:?}"
    );
    assert!(
        error.line().is_some_and(|line| line >= 1),
        "the empty-selection error must carry a source line: {error:?}"
    );
}

#[test]
fn tabs_are_rejected_with_their_line() {
    let source = "@objects\n\tcheckout css #checkout\n";
    let error = rejected(source);
    assert!(
        matches!(error, ContractError::Syntax { line: 2, .. }),
        "a tab indent must be a located syntax error on line 2, got {error:?}"
    );
}

#[test]
fn an_unknown_profile_is_rejected() {
    let error = Contract::from_galen(CENTRAL, "galen-next-v2")
        .expect_err("an unknown profile must be rejected");
    assert!(
        matches!(error, ContractError::UnsupportedProfile { .. }),
        "the profile rejection should be explicit, got {error:?}"
    );
}

#[test]
fn multiple_assertions_are_not_recovered_partially() {
    let source = "@objects\n    checkout css #checkout\n\n= Checkout =\n    checkout:\n        \
                  width 240 to 720 px\n        width 100 px\n";
    let error = rejected(source);
    assert!(
        matches!(error, ContractError::UnsupportedFeature { line: 7, .. }),
        "a second assertion must not be ignored, got {error:?}"
    );
}

#[rstest]
#[case("@objects\n    check! css #checkout\n", 2, "syntax")]
#[case(
    "@objects\n    checkout css #checkout\n\n= Checkout =\n    check!:\n        width 0 px\n",
    5,
    "syntax"
)]
#[case("@objects\n    café css #checkout\n", 2, "syntax")]
#[case(
    "@objects\n    checkout css #checkout\n\n= Checkout =\n    café:\n        width 0 px\n",
    5,
    "syntax"
)]
fn malformed_object_names_are_syntax_errors(
    #[case] source: &str,
    #[case] line: u32,
    #[case] kind: &str,
) {
    let error = rejected(source);
    assert!(
        matches!(error, ContractError::Syntax { line: actual, .. } if actual == line),
        "a malformed {kind} object name on line {line} must be syntax, got {error:?}"
    );
}

#[rstest]
#[case("@objects\n    item-* css #item\n", 2)]
#[case("@objects\n    * css #item\n", 2)]
#[case(
    "@objects\n    item-* css #item\n\n= Items =\n    item-*:\n        width 0 px\n",
    2
)]
fn wildcard_object_names_are_unsupported(#[case] source: &str, #[case] line: u32) {
    let error = rejected(source);
    assert!(
        matches!(error, ContractError::UnsupportedFeature { line: actual, ref feature, .. }
            if actual == line && feature.contains("wildcard")),
        "a wildcard object name on line {line} must be named unsupported, got {error:?}"
    );
}

#[test]
fn hyphenated_object_names_and_selectors_keep_css_rules() {
    for selector in ["#-checkout", "#--", "#_a"] {
        let source = format!(
            "@objects\n    checkout-panel css {selector}\n\n= Checkout =\n    \
             checkout-panel:\n        width 0 px\n"
        );
        let contract = compile(&source).expect("a valid identifier name and selector are admitted");
        assert_eq!(
            contract.object().as_str(),
            "checkout-panel",
            "the hyphenated object name must be admitted"
        );
        assert_eq!(
            contract.selector().as_str(),
            selector,
            "the identifier selector {selector} must be admitted"
        );
    }
    for selector in ["#-1", "#-", "#123", "#-0a", "#\\31"] {
        let source = format!("@objects\n    checkout css {selector}\n");
        let error = rejected(&source);
        assert!(
            matches!(error, ContractError::UnsupportedFeature { .. }),
            "the selector {selector} must stay unsupported, got {error:?}"
        );
    }
}

#[test]
fn standalone_predicate_cap_checks_the_original_length() {
    let prefix = "width 0 px";
    let at_cap = format!("{prefix}{}", " ".repeat(MAX_SOURCE_BYTES - prefix.len()));
    assert!(
        compile_width_predicate(&at_cap).is_ok(),
        "a predicate padded to exactly the cap must compile"
    );
    let over_trailing = format!("{at_cap} ");
    assert!(
        matches!(
            compile_width_predicate(&over_trailing),
            Err(ContractError::TooLarge { actual, .. }) if actual == MAX_SOURCE_BYTES + 1
        ),
        "one trailing byte over the cap must be TooLarge"
    );
    let over_interior = format!("{} {prefix}", " ".repeat(MAX_SOURCE_BYTES - prefix.len()));
    assert!(
        matches!(
            compile_width_predicate(&over_interior),
            Err(ContractError::TooLarge { actual, .. }) if actual == MAX_SOURCE_BYTES + 1
        ),
        "over-cap leading whitespace must be counted before trimming"
    );
}
