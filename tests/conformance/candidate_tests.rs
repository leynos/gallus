//! Unit tests for the prediction-backed candidates.
//!
//! The reference candidate follows the authors' predictions; the negative
//! controls flip a bound, accept everything, or apply both bound mutations.

use rstest::{fixture, rstest};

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

#[fixture]
fn predictions() -> Predictions {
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

#[rstest]
fn reference_candidate_returns_predictions(predictions: Predictions) {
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

#[rstest]
#[case::exclusive_upper(CandidateMode::ExclusiveUpper, &[720])]
#[case::exclusive_both(CandidateMode::ExclusiveBoth, &[240, 720])]
fn exclusive_bound_candidates_fail_at_the_mutated_bounds(
    #[case] mode: CandidateMode,
    #[case] failing_widths: &[i64],
    predictions: Predictions,
) {
    let candidate = PredictionCandidate::new(predictions, mode);
    for width in failing_widths {
        let query = ValidationQuery {
            spec: "width 240 to 720 px".to_owned(),
            object: "object".to_owned(),
            observation: Observation::displayed(Area {
                left: 0,
                top: 0,
                width: *width,
                height: 100,
            }),
        };
        assert_eq!(
            candidate.evaluate(&query),
            ValidationAnswer::Failed {
                reason: crate::domain::FailureReason::OutOfRange,
                messages: Vec::new()
            },
            "the {mode:?} mutant should fail at width {width}"
        );
    }
}

#[rstest]
fn accept_everything_candidate_accepts_a_predicted_rejection(predictions: Predictions) {
    let candidate = PredictionCandidate::new(predictions, CandidateMode::AcceptEverything);
    let answer = candidate.recognize(&SyntaxQuery {
        mode: crate::domain::SyntaxMode::Line,
        source: "width 100".to_owned(),
    });
    assert!(
        matches!(answer, crate::domain::SyntaxAnswer::Accepted { .. }),
        "the accept-everything candidate must accept a rejected source"
    );
}

#[rstest]
fn flipped_candidate_changes_the_upper_inclusive_flag(predictions: Predictions) {
    let candidate = PredictionCandidate::new(predictions, CandidateMode::FlipUpperInclusive);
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
