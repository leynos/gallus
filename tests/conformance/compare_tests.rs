//! Unit tests for candidate-versus-oracle comparison.
//!
//! The tests pin each disagreement kind and the rule that a harness failure
//! is inconclusive whatever the candidate said.

use rstest::rstest;

use crate::{
    compare::{Comparison, DiscrepancyKind, compare, inconclusive_batch},
    domain::{
        BatchFailure,
        CaseFailure,
        CaseId,
        CaseOutcome,
        Diagnostic,
        Observation,
        OracleAnswer,
        Query,
        SyntaxAnswer,
        SyntaxMode,
        SyntaxQuery,
        ValidationAnswer,
        ValidationQuery,
    },
    structure::{Axis, Bound, NormalizedStructure, RangeForm, RangeStructure, Unit},
};

fn syntax_query() -> Query {
    Query::Syntax(SyntaxQuery {
        mode: SyntaxMode::Line,
        source: "width 240 to 720 px".to_owned(),
    })
}

fn validation_query() -> Query {
    Query::Validation(ValidationQuery {
        spec: "width 240 to 720 px".to_owned(),
        object: "object".to_owned(),
        observation: Observation::absent(),
    })
}

fn structure(width: i64) -> NormalizedStructure {
    NormalizedStructure::Width(RangeStructure {
        form: RangeForm::Exact,
        unit: Unit::CssPx,
        lower: Some(Bound::new(width.to_string(), 0, true)),
        upper: Some(Bound::new(width.to_string(), 0, true)),
    })
}

fn syntax_accepted(width: i64) -> OracleAnswer {
    OracleAnswer::Syntax(SyntaxAnswer::Accepted {
        structure: structure(width),
    })
}

fn syntax_rejected(line: u32) -> OracleAnswer {
    OracleAnswer::Syntax(SyntaxAnswer::Rejected {
        diagnostic: Diagnostic::new(Some(line), "bad"),
    })
}

fn validation(answer: ValidationAnswer) -> OracleAnswer { OracleAnswer::Validation(answer) }

fn answered(answer: OracleAnswer) -> CaseOutcome { CaseOutcome::Answered(answer) }

#[rstest]
#[case::identical(syntax_accepted(240), syntax_accepted(240), Comparison::Agree)]
#[case::structure_differs(
    syntax_accepted(240),
    syntax_accepted(241),
    Comparison::Discrepancy(DiscrepancyKind::Structural)
)]
#[case::candidate_rejects(
    syntax_accepted(240),
    syntax_rejected(1),
    Comparison::Discrepancy(DiscrepancyKind::Recognition)
)]
#[case::candidate_accepts(
    syntax_rejected(1),
    syntax_accepted(240),
    Comparison::Discrepancy(DiscrepancyKind::Rejection)
)]
#[case::same_rejection_line(syntax_rejected(3), syntax_rejected(3), Comparison::Agree)]
#[case::different_rejection_line(
    syntax_rejected(3),
    syntax_rejected(4),
    Comparison::Discrepancy(DiscrepancyKind::Recognition)
)]
fn syntax_comparisons_are_exact(
    #[case] oracle: OracleAnswer,
    #[case] candidate: OracleAnswer,
    #[case] expected: Comparison,
) {
    let actual = compare(&syntax_query(), &answered(oracle), &candidate);
    assert_eq!(actual, expected, "syntax comparison should match the table");
}

#[rstest]
#[case::both_pass(ValidationAnswer::Passed, ValidationAnswer::Passed, Comparison::Agree)]
#[case::oracle_passes_candidate_fails(
    ValidationAnswer::Passed,
    ValidationAnswer::Failed {
        reason: crate::domain::FailureReason::OutOfRange,
        messages: Vec::new()
    },
    Comparison::Discrepancy(DiscrepancyKind::Semantic)
)]
#[case::same_failure(
    ValidationAnswer::Failed {
        reason: crate::domain::FailureReason::Absent,
        messages: vec!["a".to_owned()]
    },
    ValidationAnswer::Failed {
        reason: crate::domain::FailureReason::Absent,
        messages: vec!["b".to_owned()]
    },
    Comparison::Agree
)]
#[case::different_failure_reason(
    ValidationAnswer::Failed {
        reason: crate::domain::FailureReason::Absent,
        messages: Vec::new()
    },
    ValidationAnswer::Failed {
        reason: crate::domain::FailureReason::OutOfRange,
        messages: Vec::new()
    },
    Comparison::Discrepancy(DiscrepancyKind::Semantic)
)]
#[case::candidate_rejects(
    ValidationAnswer::Passed,
    ValidationAnswer::Rejected {
        diagnostic: Diagnostic::new(None, "bad")
    },
    Comparison::Discrepancy(DiscrepancyKind::Recognition)
)]
#[case::candidate_accepts_a_rejected_spec(
    ValidationAnswer::Rejected {
        diagnostic: Diagnostic::new(None, "bad")
    },
    ValidationAnswer::Passed,
    Comparison::Discrepancy(DiscrepancyKind::Rejection)
)]
fn validation_comparisons_are_exact(
    #[case] oracle: ValidationAnswer,
    #[case] candidate: ValidationAnswer,
    #[case] expected: Comparison,
) {
    let actual = compare(
        &validation_query(),
        &answered(validation(oracle)),
        &validation(candidate),
    );
    assert_eq!(
        actual, expected,
        "validation comparison should match the table"
    );
}

#[test]
fn a_case_failure_is_inconclusive_whatever_the_candidate_says() {
    let oracle = CaseOutcome::Failed(CaseFailure::OracleException {
        detail: "boom".to_owned(),
    });
    for candidate in [syntax_accepted(240), syntax_rejected(1)] {
        let comparison = compare(&syntax_query(), &oracle, &candidate);
        assert!(
            comparison.is_inconclusive(),
            "a case failure must never become agreement or discrepancy"
        );
    }
}

#[test]
fn a_batch_failure_is_inconclusive() {
    let failure = BatchFailure::OracleTimeout;
    let comparison = inconclusive_batch(&failure);
    assert!(
        comparison.is_inconclusive(),
        "a batch failure must compare as inconclusive"
    );
    assert_eq!(
        comparison,
        Comparison::Inconclusive(crate::domain::HarnessFailure::Batch(failure)),
        "the batch failure should be carried through unchanged"
    );
}

#[test]
fn wrong_answer_family_is_a_recognition_discrepancy() {
    let oracle = answered(validation(ValidationAnswer::Passed));
    let candidate = syntax_accepted(240);
    assert_eq!(
        compare(&validation_query(), &oracle, &candidate),
        Comparison::Discrepancy(DiscrepancyKind::Recognition),
        "answering a validation query with a syntax answer misrecognizes the query"
    );
}

fn assert_each_candidate_classifies(
    query: &Query,
    oracle: &OracleAnswer,
    candidates: &[OracleAnswer],
) {
    for candidate in candidates {
        let comparison = compare(query, &answered(oracle.clone()), candidate);
        assert!(
            matches!(comparison, Comparison::Agree | Comparison::Discrepancy(_)),
            "answered products must classify as agreement or discrepancy"
        );
    }
}

#[test]
fn every_answer_family_maps_to_one_comparison() {
    let oracle_answers = [
        syntax_accepted(240),
        syntax_rejected(1),
        validation(ValidationAnswer::Passed),
        validation(ValidationAnswer::Failed {
            reason: crate::domain::FailureReason::Absent,
            messages: Vec::new(),
        }),
        validation(ValidationAnswer::Rejected {
            diagnostic: Diagnostic::new(None, "bad"),
        }),
    ];
    let candidates = [
        syntax_accepted(240),
        syntax_rejected(1),
        validation(ValidationAnswer::Passed),
        validation(ValidationAnswer::Failed {
            reason: crate::domain::FailureReason::OutOfRange,
            messages: Vec::new(),
        }),
        validation(ValidationAnswer::Rejected {
            diagnostic: Diagnostic::new(None, "bad"),
        }),
    ];
    for query in [syntax_query(), validation_query()] {
        for oracle in &oracle_answers {
            assert_each_candidate_classifies(&query, oracle, &candidates);
        }
    }
    let id = CaseId::new("case");
    assert_eq!(id.as_str(), "case", "case identifiers round-trip as text");
    let axis = structure(240).axis();
    assert_eq!(axis, Some(Axis::Width), "the fixture should be a width");
}
