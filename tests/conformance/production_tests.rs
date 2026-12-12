//! Conformance evidence for the production compiler.
//!
//! Every page case has an explicit disposition. Eligible cases are compared
//! against their recorded answers through the same comparison function the
//! prediction candidates use, so the production parser is measured by the same
//! standard rather than by a private assertion. Excluded cases state why the
//! admitted profile does not cover them.

use std::{collections::BTreeSet, fmt::Write as _};

use gallus::{
    contract::compile_width_predicate,
    width::{CssPixels, WidthVerdict},
};

use crate::{
    acceptance::load,
    candidate::Candidate,
    compare::{Comparison, compare},
    corpus::Case,
    domain::{CaseOutcome, FailureReason, OracleAnswer, Query, SyntaxMode, ValidationAnswer},
    production::{PageDisposition, ProductionCandidate, evaluate_observation, page_disposition},
    test_support::required,
};

fn is_page_case(case: &Case) -> bool {
    matches!(&case.query, Query::Syntax(query) if query.mode == SyntaxMode::Page)
}

fn page_cases(corpus: &crate::corpus::Corpus) -> impl Iterator<Item = &Case> {
    corpus.cases.iter().filter(|case| is_page_case(case))
}

fn disposition(case: &Case) -> PageDisposition {
    match page_disposition(case.id.as_str()) {
        Ok(disposition) => disposition,
        Err(message) => panic!("{message}"),
    }
}

fn accepted_by_oracle(outcome: &CaseOutcome) -> bool {
    matches!(
        outcome,
        CaseOutcome::Answered(OracleAnswer::Syntax(
            crate::domain::SyntaxAnswer::Accepted { .. }
        ))
    )
}

#[test]
fn every_page_case_has_an_explicit_disposition() {
    let corpus = required(load());
    let missing: Vec<_> = page_cases(&corpus)
        .filter(|case| page_disposition(case.id.as_str()).is_err())
        .map(|case| case.id.to_string())
        .collect();
    assert!(
        missing.is_empty(),
        "page cases without a disposition: {missing:?}"
    );
}

#[test]
fn the_production_candidate_agrees_on_eligible_page_cases() {
    let corpus = required(load());
    let answers = corpus.recorded_answers();
    let candidate = ProductionCandidate;
    let mut eligible = Vec::new();
    let mut excluded = Vec::new();
    let mut discrepancies = Vec::new();
    let mut accepted = BTreeSet::new();
    let mut rejected = BTreeSet::new();
    for case in page_cases(&corpus) {
        match disposition(case) {
            PageDisposition::Eligible(reason) => {
                let outcome = answers
                    .get(&case.id)
                    .unwrap_or_else(|| panic!("no recorded answer for {}", case.id));
                let Query::Syntax(query) = &case.query else {
                    panic!("a page case must be a syntax query");
                };
                let answer = OracleAnswer::Syntax(candidate.recognize(query));
                if let Comparison::Discrepancy(kind) = compare(&case.query, outcome, &answer) {
                    discrepancies.push(format!("{}: {kind:?}", case.id));
                }
                let class = if accepted_by_oracle(outcome) {
                    accepted.insert(case.id.clone());
                    "accepted"
                } else {
                    rejected.insert(case.id.clone());
                    "rejected"
                };
                eligible.push(format!("{}: {class}; {reason}", case.id));
            }
            PageDisposition::Excluded(reason) => {
                excluded.push(format!("{}: {reason}", case.id));
            }
        }
    }
    assert!(
        discrepancies.is_empty(),
        "eligible page cases disagree with the oracle: {discrepancies:?}"
    );
    assert!(
        !accepted.is_empty(),
        "eligible page coverage must include at least one accepted source"
    );
    assert!(
        !rejected.is_empty(),
        "eligible page coverage must include at least one rejected source"
    );
    assert!(
        !excluded.is_empty(),
        "the report must name the page cases outside the profile"
    );
    let report = render(&ReportSections {
        eligible: &eligible,
        excluded: &excluded,
    });
    insta::assert_snapshot!("production-page-report", report);
}

struct ReportSections<'a> {
    eligible: &'a [String],
    excluded: &'a [String],
}

#[derive(Clone, Copy)]
enum SectionLabel {
    Eligible,
    Excluded,
}

impl SectionLabel {
    const fn name(self) -> &'static str {
        match self {
            Self::Eligible => "eligible",
            Self::Excluded => "excluded",
        }
    }
}

fn render(sections: &ReportSections<'_>) -> String {
    render_report("Production page report", sections)
}

fn render_report(title: &str, sections: &ReportSections<'_>) -> String {
    let mut text = format!("{title}\n");
    render_section(&mut text, SectionLabel::Eligible, sections.eligible);
    render_section(&mut text, SectionLabel::Excluded, sections.excluded);
    text
}

fn render_section(text: &mut String, label: SectionLabel, lines: &[String]) {
    writeln!(text, "  {}: {}", label.name(), lines.len()).expect("writing to a String cannot fail");
    for line in lines {
        writeln!(text, "    {line}").expect("writing to a String cannot fail");
    }
}

/// A validation case's place in the evaluator's claim.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ValidationDisposition {
    Eligible(&'static str),
    Excluded(&'static str),
}

fn validation_disposition(case: &Case) -> ValidationDisposition {
    let Query::Validation(query) = &case.query else {
        panic!("{} is not a validation case", case.id);
    };
    match compile_width_predicate(&query.spec) {
        Ok(_) => {}
        Err(gallus::contract::ContractError::UnsupportedFeature { .. }) => {
            return ValidationDisposition::Excluded(
                "specification is outside the admitted width profile",
            );
        }
        Err(gallus::contract::ContractError::ReversedBounds { .. }) => {
            return ValidationDisposition::Excluded(
                "reversed range is outside the evaluated domain",
            );
        }
        Err(_) => {
            return ValidationDisposition::Excluded("specification is not admitted");
        }
    }
    let observation = query.observation;
    if !observation.present || !observation.displayed {
        return ValidationDisposition::Eligible("presence or displayed-state witness");
    }
    let Some(area) = observation.area else {
        return ValidationDisposition::Excluded("displayed observation has no rectangle");
    };
    if area.width < 0 {
        return ValidationDisposition::Excluded(
            "negative measurement is outside the admitted domain",
        );
    }
    if u32::try_from(area.width)
        .ok()
        .and_then(CssPixels::new)
        .is_none()
    {
        return ValidationDisposition::Excluded("measurement exceeds the admitted 32-bit domain");
    }
    ValidationDisposition::Eligible("admitted integer width witness")
}

fn validation_answer(outcome: &CaseOutcome) -> &'static str {
    match outcome {
        CaseOutcome::Answered(OracleAnswer::Validation(ValidationAnswer::Passed)) => "passed",
        CaseOutcome::Answered(OracleAnswer::Validation(ValidationAnswer::Failed { .. })) => {
            "failed"
        }
        CaseOutcome::Answered(OracleAnswer::Validation(ValidationAnswer::Rejected { .. })) => {
            "rejected"
        }
        _ => "harness failure",
    }
}

#[test]
fn the_production_evaluator_agrees_on_eligible_validation_cases() {
    let corpus = required(load());
    let answers = corpus.recorded_answers();
    let candidate = ProductionCandidate;
    let mut eligible = Vec::new();
    let mut excluded = Vec::new();
    let mut discrepancies = Vec::new();
    let mut passing = BTreeSet::new();
    let mut failing = BTreeSet::new();
    for case in corpus
        .cases
        .iter()
        .filter(|case| matches!(case.query, Query::Validation(_)))
    {
        let Query::Validation(query) = &case.query else {
            continue;
        };
        let outcome = answers
            .get(&case.id)
            .unwrap_or_else(|| panic!("no recorded answer for {}", case.id));
        match validation_disposition(case) {
            ValidationDisposition::Eligible(reason) => {
                let answer = OracleAnswer::Validation(candidate.evaluate(query));
                if let Comparison::Discrepancy(kind) = compare(&case.query, outcome, &answer) {
                    discrepancies.push(format!("{}: {kind:?}", case.id));
                }
                let class = validation_answer(outcome);
                if class == "failed" {
                    failing.insert(case.id.clone());
                } else if class == "passed" {
                    passing.insert(case.id.clone());
                }
                eligible.push(format!("{}: {class}; {reason}", case.id));
            }
            ValidationDisposition::Excluded(reason) => {
                excluded.push(format!("{}: {reason}", case.id));
            }
        }
    }
    assert!(
        discrepancies.is_empty(),
        "eligible validation cases disagree with the oracle: {discrepancies:?}"
    );
    assert!(
        !passing.is_empty(),
        "eligible validation coverage must include a passing witness"
    );
    assert!(
        !failing.is_empty(),
        "eligible validation coverage must include a failing witness"
    );
    assert!(
        !excluded.is_empty(),
        "the report must name the validation cases outside the profile"
    );
    insta::assert_snapshot!(
        "production-validation-report",
        render_validation(&ReportSections {
            eligible: &eligible,
            excluded: &excluded,
        })
    );
}

fn render_validation(sections: &ReportSections<'_>) -> String {
    render_report("Production validation report", sections)
}

#[test]
fn the_central_width_witnesses_classify_exactly() {
    let range = compile_width_predicate("width 240 to 720 px")
        .expect("the central width range should be admitted");
    let classify = |value: u32| {
        range.classify(CssPixels::new(value).expect("the witness is an admitted measurement"))
    };
    assert_eq!(
        classify(239),
        WidthVerdict::BelowLower { deficit: 1 },
        "239 must be one pixel below the lower bound"
    );
    assert_eq!(
        classify(240),
        WidthVerdict::Inside,
        "240 must be inside the inclusive range"
    );
    assert_eq!(
        classify(720),
        WidthVerdict::Inside,
        "720 must be inside the inclusive range"
    );
    assert_eq!(
        classify(721),
        WidthVerdict::AboveUpper { excess: 1 },
        "721 must be one pixel above the upper bound"
    );
}

#[test]
fn presence_and_displayed_state_are_measured_before_width() {
    let absent = evaluate_observation("width 240 to 720 px", &crate::domain::Observation::absent());
    assert!(
        matches!(
            absent,
            ValidationAnswer::Failed {
                reason: FailureReason::Absent,
                ..
            }
        ),
        "an absent object must be an absent failure, got {absent:?}"
    );
    let hidden = evaluate_observation(
        "width 240 to 720 px",
        &crate::domain::Observation::hidden(crate::domain::Area {
            left: 0,
            top: 0,
            width: 720,
            height: 100,
        }),
    );
    assert!(
        matches!(
            hidden,
            ValidationAnswer::Failed {
                reason: FailureReason::NotVisible,
                ..
            }
        ),
        "a hidden object must be a not-visible failure, got {hidden:?}"
    );
}

#[test]
fn excluded_validation_cases_name_the_domain_boundary() {
    let corpus = required(load());
    let find = |id: &str| {
        corpus
            .cases
            .iter()
            .find(|case| case.id.as_str() == id)
            .unwrap_or_else(|| panic!("the corpus should contain {id}"))
    };
    assert!(
        matches!(
            validation_disposition(find("dim-decimal-240")),
            ValidationDisposition::Excluded(reason) if reason.contains("admitted width profile")
        ),
        "a fractional specification must be excluded by the profile"
    );
    assert!(
        matches!(
            validation_disposition(find("dim-zero-exact-below")),
            ValidationDisposition::Excluded(reason) if reason.contains("negative measurement")
        ),
        "a negative measurement must be excluded by the domain"
    );
    assert!(
        matches!(
            validation_disposition(find("dim-reversed-500")),
            ValidationDisposition::Excluded(reason) if reason.contains("reversed range")
        ),
        "a reversed range must be excluded before evaluation"
    );
}
