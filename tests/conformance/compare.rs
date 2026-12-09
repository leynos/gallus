//! Classification of a candidate's answer against the oracle's answer.
//!
//! Four kinds of disagreement are distinguished because each names a
//! different defect: the candidate rejected a source the oracle accepted
//! (`recognition`), accepted one the oracle rejected (`rejection`), agreed on
//! acceptance but produced a different structure (`structural`), or evaluated
//! a parsed predicate differently (`semantic`). A harness failure is never any
//! of these: it compares as `inconclusive` whatever the candidate said.

use crate::domain::{
    BatchFailure,
    CaseOutcome,
    HarnessFailure,
    OracleAnswer,
    Query,
    SyntaxAnswer,
    ValidationAnswer,
};

/// How a candidate's answer relates to the oracle's.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Comparison {
    /// The candidate and the oracle agree.
    Agree,
    /// The candidate and the oracle disagree in a named way.
    Discrepancy(DiscrepancyKind),
    /// The oracle did not answer, so the candidate's answer is not evidence.
    Inconclusive(HarnessFailure),
}

/// The named ways a candidate can disagree with the oracle.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum DiscrepancyKind {
    /// The candidate rejected a source the oracle accepted, or rejected it at
    /// a different line.
    Recognition,
    /// The candidate accepted a source the oracle rejected.
    Rejection,
    /// Both accepted, but the normalized structures differ.
    Structural,
    /// Both parsed the predicate, but the verdicts differ.
    Semantic,
}

impl Comparison {
    /// Reports whether this comparison is inconclusive.
    #[must_use]
    pub(crate) const fn is_inconclusive(&self) -> bool { matches!(self, Self::Inconclusive(_)) }

    /// Returns the harness failure carried by an inconclusive comparison.
    #[must_use]
    pub(crate) const fn inconclusive_failure(&self) -> Option<&HarnessFailure> {
        match self {
            Self::Inconclusive(failure) => Some(failure),
            Self::Agree | Self::Discrepancy(_) => None,
        }
    }

    /// Returns the discrepancy kind, if this is a discrepancy.
    #[must_use]
    pub(crate) const fn discrepancy_kind(&self) -> Option<DiscrepancyKind> {
        match self {
            Self::Discrepancy(kind) => Some(*kind),
            Self::Agree | Self::Inconclusive(_) => None,
        }
    }
}

/// Compares one case's oracle outcome with a candidate's answer.
pub(crate) fn compare(
    query: &Query,
    outcome: &CaseOutcome,
    candidate: &OracleAnswer,
) -> Comparison {
    match outcome {
        CaseOutcome::Failed(failure) => {
            Comparison::Inconclusive(HarnessFailure::Case(failure.clone()))
        }
        CaseOutcome::Answered(oracle) => compare_answered(query, oracle, candidate),
    }
}

/// Builds the inconclusive comparison for a whole batch that produced no
/// answers.
#[must_use]
pub(crate) fn inconclusive_batch(failure: &BatchFailure) -> Comparison {
    Comparison::Inconclusive(HarnessFailure::Batch(failure.clone()))
}

fn compare_answered(
    query: &Query,
    oracle_answer: &OracleAnswer,
    candidate_answer: &OracleAnswer,
) -> Comparison {
    match (query, oracle_answer, candidate_answer) {
        (Query::Syntax(_), OracleAnswer::Syntax(oracle), OracleAnswer::Syntax(candidate)) => {
            compare_syntax(oracle, candidate)
        }
        (
            Query::Validation(_),
            OracleAnswer::Validation(oracle),
            OracleAnswer::Validation(candidate),
        ) => compare_validation(oracle, candidate),
        // A candidate port that answers with the wrong answer family has
        // misrecognized the query itself.
        (..) => Comparison::Discrepancy(DiscrepancyKind::Recognition),
    }
}

fn compare_syntax(oracle: &SyntaxAnswer, candidate: &SyntaxAnswer) -> Comparison {
    match (oracle, candidate) {
        (SyntaxAnswer::Accepted { structure: o }, SyntaxAnswer::Accepted { structure: c }) => {
            agree_or(o == c, DiscrepancyKind::Structural)
        }
        (SyntaxAnswer::Accepted { .. }, SyntaxAnswer::Rejected { .. }) => {
            Comparison::Discrepancy(DiscrepancyKind::Recognition)
        }
        (SyntaxAnswer::Rejected { .. }, SyntaxAnswer::Accepted { .. }) => {
            Comparison::Discrepancy(DiscrepancyKind::Rejection)
        }
        (SyntaxAnswer::Rejected { diagnostic: o }, SyntaxAnswer::Rejected { diagnostic: c }) => {
            agree_or(o.line == c.line, DiscrepancyKind::Recognition)
        }
    }
}

fn compare_validation(oracle: &ValidationAnswer, candidate: &ValidationAnswer) -> Comparison {
    match (oracle, candidate) {
        (ValidationAnswer::Passed, ValidationAnswer::Passed) => Comparison::Agree,
        (ValidationAnswer::Passed, ValidationAnswer::Failed { .. })
        | (ValidationAnswer::Failed { .. }, ValidationAnswer::Passed) => {
            Comparison::Discrepancy(DiscrepancyKind::Semantic)
        }
        (
            ValidationAnswer::Failed { reason: o, .. },
            ValidationAnswer::Failed { reason: c, .. },
        ) => agree_or(o == c, DiscrepancyKind::Semantic),
        (ValidationAnswer::Rejected { .. }, ValidationAnswer::Passed)
        | (ValidationAnswer::Rejected { .. }, ValidationAnswer::Failed { .. }) => {
            Comparison::Discrepancy(DiscrepancyKind::Rejection)
        }
        (ValidationAnswer::Passed, ValidationAnswer::Rejected { .. })
        | (ValidationAnswer::Failed { .. }, ValidationAnswer::Rejected { .. }) => {
            Comparison::Discrepancy(DiscrepancyKind::Recognition)
        }
        (
            ValidationAnswer::Rejected { diagnostic: o },
            ValidationAnswer::Rejected { diagnostic: c },
        ) => agree_or(o.line == c.line, DiscrepancyKind::Recognition),
    }
}

const fn agree_or(agrees: bool, kind: DiscrepancyKind) -> Comparison {
    if agrees {
        Comparison::Agree
    } else {
        Comparison::Discrepancy(kind)
    }
}
