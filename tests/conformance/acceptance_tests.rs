//! Acceptance tests over the committed corpus.
//!
//! These tests exercise the helpers in [`acceptance`](crate::acceptance): the
//! reference candidate agrees with every recorded answer, each wrong candidate
//! has its exact footprint, every accepted structure matches its prediction,
//! and the rendered reports are stable.

use std::collections::{BTreeMap, BTreeSet};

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
        measured,
        predicted_range,
    },
    candidate::CandidateMode,
    compare::DiscrepancyKind,
    corpus::{Case, Corpus},
    domain::{
        CaseId,
        CaseOutcome,
        Observation,
        OracleAnswer,
        Prediction,
        Query,
        SyntaxAnswer,
        WitnessClass,
    },
    structure::NormalizedStructure,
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

fn validate_witnesses(corpus: &Corpus) -> Result<(), String> {
    let mut by_spec: BTreeMap<String, BTreeSet<WitnessClass>> = BTreeMap::new();
    for case in &corpus.cases {
        if case.is_excluded() {
            continue;
        }
        let Query::Validation(query) = &case.query else {
            continue;
        };
        let Some(prediction) = &case.prediction else {
            continue;
        };
        let Prediction::Validation { witness, structure } = prediction else {
            return Err(format!(
                "validation case {} has a syntax prediction",
                case.id
            ));
        };
        by_spec
            .entry(query.spec.clone())
            .or_default()
            .insert(*witness);
        check_witness(case, *witness, structure)?;
    }
    for (spec, witnesses) in &by_spec {
        let first = corpus
            .cases
            .iter()
            .find(|case| match &case.query {
                Query::Validation(query) => &query.spec == spec,
                Query::Syntax(_) => false,
            })
            .and_then(predicted_range);
        let Some(range) = first else {
            continue;
        };
        if range.lower.as_ref().is_some_and(|bound| bound.inclusive) {
            require(witnesses, WitnessClass::BelowLower, spec)?;
            require(witnesses, WitnessClass::AtLower, spec)?;
        }
        if range.upper.as_ref().is_some_and(|bound| bound.inclusive) {
            require(witnesses, WitnessClass::AtUpper, spec)?;
            require(witnesses, WitnessClass::AboveUpper, spec)?;
        }
    }
    let central = by_spec
        .get("width 240 to 720 px")
        .ok_or_else(|| "the central width range has no witnesses".to_owned())?;
    for witness in [
        WitnessClass::BelowLower,
        WitnessClass::AtLower,
        WitnessClass::Inside,
        WitnessClass::AtUpper,
        WitnessClass::AboveUpper,
        WitnessClass::Absent,
        WitnessClass::NotDisplayed,
    ] {
        require(central, witness, "width 240 to 720 px")?;
    }
    Ok(())
}

fn require(
    witnesses: &BTreeSet<WitnessClass>,
    witness: WitnessClass,
    spec: &str,
) -> Result<(), String> {
    if witnesses.contains(&witness) {
        Ok(())
    } else {
        Err(format!("{spec} lacks the {witness:?} witness"))
    }
}

fn check_witness(
    case: &Case,
    witness: WitnessClass,
    structure: &NormalizedStructure,
) -> Result<(), String> {
    let observation = match &case.query {
        Query::Validation(query) => query.observation,
        Query::Syntax(_) => return Ok(()),
    };
    match witness {
        WitnessClass::Absent => return check_absent(case, &observation),
        WitnessClass::NotDisplayed => return check_not_displayed(case, &observation),
        _ => {}
    }
    check_boundary(case, witness, structure)
}

fn check_absent(case: &Case, observation: &Observation) -> Result<(), String> {
    if observation.present {
        Err(format!("case {} claims absent but is present", case.id))
    } else {
        Ok(())
    }
}

fn check_not_displayed(case: &Case, observation: &Observation) -> Result<(), String> {
    if observation.present && !observation.displayed {
        Ok(())
    } else {
        Err(format!("case {} is not a hidden witness", case.id))
    }
}

fn check_boundary(
    case: &Case,
    witness: WitnessClass,
    structure: &NormalizedStructure,
) -> Result<(), String> {
    let Some(axis) = structure.axis() else {
        return Ok(());
    };
    let value = measured(case, axis)
        .ok_or_else(|| format!("case {} has a witness but no measurement", case.id))?;
    let range = structure
        .range()
        .ok_or_else(|| format!("case {} has a witness but no range", case.id))?;
    let lower = range
        .lower
        .as_ref()
        .and_then(crate::structure::Bound::integer_value);
    let upper = range
        .upper
        .as_ref()
        .and_then(crate::structure::Bound::integer_value);
    let holds = match witness {
        WitnessClass::BelowLower => lower.is_some_and(|bound| value == bound - 1),
        WitnessClass::AtLower => lower == Some(value),
        WitnessClass::AboveUpper => upper.is_some_and(|bound| value == bound + 1),
        WitnessClass::AtUpper => upper == Some(value),
        WitnessClass::Inside => match (lower, upper) {
            (Some(low), Some(high)) => low < value && value < high,
            (Some(low), None) => low < value,
            (None, Some(high)) => value < high,
            (None, None) => false,
        },
        WitnessClass::Absent | WitnessClass::NotDisplayed => false,
    };
    if holds {
        Ok(())
    } else {
        Err(format!(
            "case {} is labelled {witness:?} but measures {value} against {lower:?}..{upper:?}",
            case.id
        ))
    }
}

#[test]
fn the_witness_partition_is_complete() {
    let corpus = required(load());
    required(validate_witnesses(&corpus));
}

#[test]
fn removing_the_at_upper_witness_fails_the_partition_check() {
    let mut corpus = required(load());
    corpus
        .cases
        .retain(|case| case.id.as_str() != "dim-width-range-720");
    assert!(
        validate_witnesses(&corpus).is_err(),
        "the witness check must fail when the at-upper witness is removed"
    );
}
