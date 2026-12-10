//! Wire-format translation between JSON answers and domain outcomes.
//!
//! The adapter protocol's answer documents are parsed here so the domain types
//! and their canonical forms stay free of wire-format concerns. The classifier
//! and the recorded-corpus reader both translate through this module.

use crate::domain::{
    AnswerKind,
    CaseFailure,
    CaseOutcome,
    OracleAnswer,
    SyntaxAnswer,
    ValidationAnswer,
};

/// Parses a wire answer into the typed outcome its query expects.
///
/// The caller supplies the expected kind because a `rejected` answer is valid
/// for both query families; the query, not the answer text, decides how it is
/// interpreted.
pub(crate) fn parse_answer(
    value: &serde_json::Value,
    expected: AnswerKind,
) -> Result<CaseOutcome, String> {
    let kind = value
        .get("kind")
        .and_then(serde_json::Value::as_str)
        .ok_or_else(|| "answer has no string kind".to_owned())?;
    match kind {
        "oracle_exception" => Ok(CaseOutcome::Failed(CaseFailure::OracleException {
            detail: detail_field(value)?,
        })),
        "unsupported_operation" => Ok(CaseOutcome::Failed(CaseFailure::UnsupportedOperation {
            detail: detail_field(value)?,
        })),
        "protocol_violation" => Ok(CaseOutcome::Failed(CaseFailure::ProtocolViolation {
            detail: detail_field(value)?,
        })),
        "accepted" if expected == AnswerKind::Syntax => {
            let structure = serde_json::from_value(
                value
                    .get("structure")
                    .cloned()
                    .ok_or_else(|| "accepted answer has no structure".to_owned())?,
            )
            .map_err(|error| format!("invalid structure: {error}"))?;
            Ok(CaseOutcome::Answered(OracleAnswer::Syntax(
                SyntaxAnswer::Accepted { structure },
            )))
        }
        "rejected" => {
            let diagnostic = serde_json::from_value(
                value
                    .get("diagnostic")
                    .cloned()
                    .ok_or_else(|| "rejected answer has no diagnostic".to_owned())?,
            )
            .map_err(|error| format!("invalid diagnostic: {error}"))?;
            let answer = match expected {
                AnswerKind::Syntax => OracleAnswer::Syntax(SyntaxAnswer::Rejected { diagnostic }),
                AnswerKind::Validation => {
                    OracleAnswer::Validation(ValidationAnswer::Rejected { diagnostic })
                }
            };
            Ok(CaseOutcome::Answered(answer))
        }
        "passed" if expected == AnswerKind::Validation => Ok(CaseOutcome::Answered(
            OracleAnswer::Validation(ValidationAnswer::Passed),
        )),
        "failed" if expected == AnswerKind::Validation => {
            let reason = serde_json::from_value(
                value
                    .get("reason")
                    .cloned()
                    .ok_or_else(|| "failed answer has no reason".to_owned())?,
            )
            .map_err(|error| format!("invalid failure reason: {error}"))?;
            let messages = value
                .get("messages")
                .cloned()
                .map_or_else(|| Ok(Vec::new()), serde_json::from_value)
                .map_err(|error| format!("invalid messages: {error}"))?;
            Ok(CaseOutcome::Answered(OracleAnswer::Validation(
                ValidationAnswer::Failed { reason, messages },
            )))
        }
        other => Err(format!("kind {other:?} is not a {expected:?} answer")),
    }
}

fn detail_field(value: &serde_json::Value) -> Result<String, String> {
    value
        .get("detail")
        .and_then(serde_json::Value::as_str)
        .map(str::to_owned)
        .ok_or_else(|| "failure answer has no string detail".to_owned())
}

/// Serializes a case outcome as one JSON value for a recorded answer.
pub(crate) fn outcome_value(outcome: &CaseOutcome) -> Result<serde_json::Value, serde_json::Error> {
    serde_json::to_value(outcome)
}
