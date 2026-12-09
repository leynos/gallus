//! Unit tests for the prediction-backed candidates.
//!
//! The reference candidate follows the authors' predictions; the negative
//! controls flip a bound, accept everything, or apply both bound mutations.

use crate::{
    candidate::{Candidate, CandidateMode, PredictionCandidate, Predictions},
    domain::{
        Area,
        Observation,
        Prediction,
        Query,
        SyntaxQuery,
        ValidationAnswer,
        ValidationQuery,
        WitnessClass,
    },
    structure::{Axis, Bound, NormalizedStructure, RangeForm, RangeStructure, Unit},
};

fn range_structure() -> NormalizedStructure {
    NormalizedStructure::Width(RangeStructure {
        form: RangeForm::Between,
        unit: Unit::CssPx,
        lower: Some(Bound::new("240".to_owned(), 0, true)),
        upper: Some(Bound::new("720".to_owned(), 0, true)),
    })
}

fn syntax_query(source: &str) -> Query {
    Query::Syntax(SyntaxQuery {
        mode: crate::domain::SyntaxMode::Line,
        source: source.to_owned(),
    })
}

fn validation_query(width: i64) -> Query {
    Query::Validation(ValidationQuery {
        spec: "width 240 to 720 px".to_owned(),
        object: "object".to_owned(),
        observation: Observation::displayed(Area {
            left: 0,
            top: 0,
            width,
            height: 100,
        }),
    })
}

fn reference_predictions() -> Predictions {
    let accepted = syntax_query("width 240 to 720 px");
    let rejected = syntax_query("width 100");
    let at_upper = validation_query(720);
    let at_lower = validation_query(240);
    let predictions: [(&Query, Prediction); 4] = [
        (
            &accepted,
            Prediction::SyntaxAccepted {
                structure: range_structure(),
            },
        ),
        (&rejected, Prediction::SyntaxRejected { line: None }),
        (
            &at_upper,
            Prediction::Validation {
                witness: WitnessClass::AtUpper,
                structure: range_structure(),
            },
        ),
        (
            &at_lower,
            Prediction::Validation {
                witness: WitnessClass::AtLower,
                structure: range_structure(),
            },
        ),
    ];
    let pairs: Vec<(&Query, &Prediction)> = predictions
        .iter()
        .map(|(query, prediction)| (*query, prediction))
        .collect();
    Predictions::from_pairs(pairs)
}

#[test]
fn reference_candidate_returns_predictions() {
    let predictions = reference_predictions();
    assert_eq!(
        predictions.len(),
        4,
        "all four predictions should be indexed"
    );
    let candidate = PredictionCandidate::new(predictions, CandidateMode::Reference);
    match candidate.recognize(&SyntaxQuery {
        mode: crate::domain::SyntaxMode::Line,
        source: "width 240 to 720 px".to_owned(),
    }) {
        crate::domain::SyntaxAnswer::Accepted { structure } => {
            assert_eq!(
                structure.axis(),
                Some(Axis::Width),
                "the accepted prediction should be a width"
            );
        }
        crate::domain::SyntaxAnswer::Rejected { .. } => {
            panic!("the reference candidate should accept this source");
        }
    }
    let query = ValidationQuery {
        spec: "width 240 to 720 px".to_owned(),
        object: "object".to_owned(),
        observation: Observation::displayed(Area {
            left: 0,
            top: 0,
            width: 720,
            height: 100,
        }),
    };
    assert_eq!(
        candidate.evaluate(&query),
        ValidationAnswer::Passed,
        "the at-upper witness should pass the reference model"
    );
}

#[test]
fn exclusive_upper_candidate_fails_the_at_upper_witness() {
    let candidate =
        PredictionCandidate::new(reference_predictions(), CandidateMode::ExclusiveUpper);
    let query = ValidationQuery {
        spec: "width 240 to 720 px".to_owned(),
        object: "object".to_owned(),
        observation: Observation::displayed(Area {
            left: 0,
            top: 0,
            width: 720,
            height: 100,
        }),
    };
    assert_eq!(
        candidate.evaluate(&query),
        ValidationAnswer::Failed {
            reason: crate::domain::FailureReason::OutOfRange,
            messages: Vec::new()
        },
        "the exclusive-upper mutant should fail exactly at the upper bound"
    );
}

#[test]
fn accept_everything_candidate_accepts_a_predicted_rejection() {
    let candidate =
        PredictionCandidate::new(reference_predictions(), CandidateMode::AcceptEverything);
    let answer = candidate.recognize(&SyntaxQuery {
        mode: crate::domain::SyntaxMode::Line,
        source: "width 100".to_owned(),
    });
    assert!(
        matches!(answer, crate::domain::SyntaxAnswer::Accepted { .. }),
        "the accept-everything candidate must accept a rejected source"
    );
}

#[test]
fn exclusive_both_candidate_fails_at_either_bound() {
    let candidate = PredictionCandidate::new(reference_predictions(), CandidateMode::ExclusiveBoth);
    for width in [240, 720] {
        let query = ValidationQuery {
            spec: "width 240 to 720 px".to_owned(),
            object: "object".to_owned(),
            observation: Observation::displayed(Area {
                left: 0,
                top: 0,
                width,
                height: 100,
            }),
        };
        assert_eq!(
            candidate.evaluate(&query),
            ValidationAnswer::Failed {
                reason: crate::domain::FailureReason::OutOfRange,
                messages: Vec::new()
            },
            "the both-mutant should fail at width {width}"
        );
    }
}

#[test]
fn flipped_candidate_changes_the_upper_inclusive_flag() {
    let candidate =
        PredictionCandidate::new(reference_predictions(), CandidateMode::FlipUpperInclusive);
    let answer = candidate.recognize(&SyntaxQuery {
        mode: crate::domain::SyntaxMode::Line,
        source: "width 240 to 720 px".to_owned(),
    });
    let crate::domain::SyntaxAnswer::Accepted { structure } = answer else {
        panic!("the flipped candidate should still accept");
    };
    let Some(range) = structure.range() else {
        panic!("fixture should be a dimension");
    };
    assert_eq!(
        range.upper.as_ref().map(|bound| bound.inclusive),
        Some(false),
        "the upper bound should have been flipped to exclusive"
    );
    assert_eq!(
        range.lower.as_ref().map(|bound| bound.inclusive),
        Some(true),
        "the lower bound should be unchanged"
    );
}
