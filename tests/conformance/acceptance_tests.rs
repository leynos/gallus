//! Acceptance tests over the committed corpus.
//!
//! These tests exercise the helpers in [`acceptance`](crate::acceptance): the
//! reference candidate agrees with every recorded answer, each wrong candidate
//! has its exact footprint, every accepted structure matches its prediction,
//! and the rendered reports are stable.

use googletest::prelude::*;
use pretty_assertions::assert_eq as pretty_assert_eq;

use crate::{
    acceptance::{
        build_report,
        discrepancy_ids,
        expected_at_lower,
        expected_at_upper,
        expected_flipped_upper,
        expected_rejected_syntax,
        load,
    },
    candidate::CandidateMode,
    compare::DiscrepancyKind,
    domain::{CaseId, CaseOutcome, OracleAnswer, Prediction, Query, SyntaxAnswer},
    test_support::{required, required_option},
};

#[test]
fn recorded_oracle_agrees_with_the_reference_candidate() {
    let corpus = required(load());
    let report = required(build_report(&corpus, CandidateMode::Reference));
    assert!(
        report.is_passing(),
        "the reference candidate should agree with every recorded answer:\n{}",
        report.render()
    );
    assert_that!(report.discrepancies.len(), eq(0));
}

#[test]
fn the_exclusive_upper_mutant_is_exposed() {
    let corpus = required(load());
    let report = required(build_report(&corpus, CandidateMode::ExclusiveUpper));
    let expected = expected_at_upper(&corpus);
    let observed = discrepancy_ids(&report, DiscrepancyKind::Semantic);
    assert!(!expected.is_empty(), "the at-upper set must not be empty");
    assert!(
        expected.contains(&CaseId::new("dim-width-range-720")),
        "the central at-upper witness must be in the expected set"
    );
    assert_eq!(
        observed, expected,
        "the exclusive-upper mutant must disagree exactly at inclusive upper bounds"
    );
}

#[test]
fn the_exclusive_lower_mutant_is_exposed() {
    let corpus = required(load());
    let report = required(build_report(&corpus, CandidateMode::ExclusiveLower));
    assert_eq!(
        discrepancy_ids(&report, DiscrepancyKind::Semantic),
        expected_at_lower(&corpus),
        "the exclusive-lower mutant must disagree exactly at inclusive lower bounds"
    );
}

#[test]
fn accepting_every_source_is_exposed() {
    let corpus = required(load());
    let report = required(build_report(&corpus, CandidateMode::AcceptEverything));
    assert_eq!(
        discrepancy_ids(&report, DiscrepancyKind::Rejection),
        expected_rejected_syntax(&corpus),
        "accepting everything must disagree exactly on the rejected syntax cases"
    );
}

#[test]
fn flipping_an_inclusive_upper_flag_is_exposed() {
    let corpus = required(load());
    let report = required(build_report(&corpus, CandidateMode::FlipUpperInclusive));
    assert_eq!(
        discrepancy_ids(&report, DiscrepancyKind::Structural),
        expected_flipped_upper(&corpus),
        "the flipped-flag candidate must disagree exactly on accepted dimensions with an upper \
         bound"
    );
}

#[test]
fn the_agreement_report_is_stable() {
    let corpus = required(load());
    let report = required(build_report(&corpus, CandidateMode::Reference));
    insta::assert_snapshot!("agreement-report", report.render());
}

#[test]
fn every_accepted_core_syntax_structure_matches_its_prediction() {
    let corpus = required(load());
    for case in &corpus.cases {
        if case.is_excluded() {
            continue;
        }
        let Some(prediction) = &case.prediction else {
            continue;
        };
        if !matches!(case.query, Query::Syntax(_)) {
            continue;
        }
        match (prediction, corpus.answer(&case.id)) {
            (
                Prediction::SyntaxAccepted {
                    structure: predicted,
                },
                Some(CaseOutcome::Answered(OracleAnswer::Syntax(SyntaxAnswer::Accepted {
                    structure: recorded,
                }))),
            ) => pretty_assert_eq!(
                recorded,
                predicted,
                "case {} should record its predicted structure",
                case.id
            ),
            (
                Prediction::SyntaxRejected { .. },
                Some(CaseOutcome::Answered(OracleAnswer::Syntax(SyntaxAnswer::Rejected {
                    ..
                }))),
            ) => {}
            (found_prediction, found_answer) => panic!(
                "case {} has prediction {found_prediction:?} but answer {found_answer:?}",
                case.id
            ),
        }
    }
}

#[test]
fn the_exclusive_upper_report_is_stable() {
    let corpus = required(load());
    let report = required(build_report(&corpus, CandidateMode::ExclusiveUpper));
    assert!(
        discrepancy_ids(&report, DiscrepancyKind::Semantic)
            .contains(&CaseId::new("dim-width-range-720")),
        "the mutant report must name the central at-upper witness"
    );
    insta::assert_snapshot!("exclusive-upper-report", report.render());
}

#[test]
fn the_central_width_structure_is_stable() {
    let corpus = required(load());
    let case = required_option(
        corpus
            .cases
            .iter()
            .find(|case| case.id.as_str() == "dim-width-between"),
        "central syntax case",
    );
    let prediction = required_option(
        case.prediction.as_ref().and_then(Prediction::structure),
        "central prediction structure",
    );
    let recorded = required_option(corpus.answer(&case.id), "central answer");
    assert_eq!(
        recorded,
        &CaseOutcome::Answered(OracleAnswer::Syntax(SyntaxAnswer::Accepted {
            structure: prediction.clone()
        })),
        "the recorded structure must equal the author's prediction"
    );
    insta::assert_snapshot!(
        "central-width-structure",
        required(serde_json::to_string_pretty(prediction))
    );
}
