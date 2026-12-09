//! Answers, case and batch failures, and the oracle port.
//!
//! The type system keeps three questions apart that a weaker design would
//! merge: whether the oracle accepted an input, whether it rejected it, and
//! whether the harness itself failed to obtain an answer. The last is never
//! evidence about the input.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::{
    query::{AnswerKind, Batch, BatchEntry, CaseId},
    structure::NormalizedStructure,
};

/// Galen's diagnostic for a syntax failure.
///
/// The line number participates in comparison; the prose is retained for
/// information and never compared.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Diagnostic {
    /// The source line Galen attributed the failure to, when it named one.
    pub(crate) line: Option<u32>,
    /// Galen's message text.
    pub(crate) message: String,
}

impl Diagnostic {
    /// Creates a diagnostic.
    #[must_use]
    pub(crate) fn new(line: Option<u32>, message: impl Into<String>) -> Self {
        Self {
            line,
            message: message.into(),
        }
    }
}

/// A syntax answer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub(crate) enum SyntaxAnswer {
    /// The source was accepted with its normalized structure.
    Accepted {
        /// The normalized structure.
        structure: NormalizedStructure,
    },
    /// The source was rejected with a diagnostic.
    Rejected {
        /// The diagnostic.
        diagnostic: Diagnostic,
    },
}

/// Why a validation predicate failed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum FailureReason {
    /// The measured value fell outside the declared range.
    OutOfRange,
    /// The object does not exist.
    Absent,
    /// The object exists but is not displayed.
    NotVisible,
    /// Galen failed for a reason this profile does not name.
    Other,
}

/// A validation answer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub(crate) enum ValidationAnswer {
    /// The predicate holds.
    Passed,
    /// The predicate does not hold.
    Failed {
        /// The semantic failure class.
        reason: FailureReason,
        /// Galen's messages, retained for information.
        messages: Vec<String>,
    },
    /// The specification line does not parse.
    Rejected {
        /// The diagnostic.
        diagnostic: Diagnostic,
    },
}

/// One oracle answer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(untagged)]
pub(crate) enum OracleAnswer {
    /// A syntax answer.
    Syntax(SyntaxAnswer),
    /// A validation answer.
    Validation(ValidationAnswer),
}

/// Why one case has no answer. Never evidence about the input.
#[derive(Debug, Clone, PartialEq, Eq, Error, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub(crate) enum CaseFailure {
    /// Galen raised something other than a syntax error.
    #[error("the oracle raised a non-syntax exception: {detail}")]
    OracleException {
        /// The exception class and message.
        detail: String,
    },
    /// The page double was asked for something it does not model.
    #[error("the page double does not model: {detail}")]
    UnsupportedOperation {
        /// What was requested.
        detail: String,
    },
    /// The response line is not a well-formed answer for its query.
    #[error("the oracle response is malformed: {detail}")]
    ProtocolViolation {
        /// What was wrong with the response.
        detail: String,
    },
}

/// Why a whole batch has no answers. Never evidence about the input.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub(crate) enum BatchFailure {
    /// No runnable Java program or no oracle build.
    #[error("the oracle is unavailable: {0}")]
    OracleUnavailable(String),
    /// The child exceeded the harness deadline.
    #[error("the oracle exceeded its deadline")]
    OracleTimeout,
    /// The child ended abnormally.
    #[error("the oracle ended abnormally while answering {in_progress:?}: {detail}")]
    OracleCrash {
        /// The query in progress when the child ended, when one was named.
        in_progress: Option<CaseId>,
        /// A bounded tail of the child's standard error.
        detail: String,
    },
    /// The oracle's identity differs from the corpus manifest.
    #[error("the oracle identity differs from the corpus manifest: {0}")]
    PinMismatch(String),
}

/// One case's outcome: an answer or a well-typed failure.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(untagged)]
pub(crate) enum CaseOutcome {
    /// The oracle answered.
    Answered(OracleAnswer),
    /// The oracle could not answer this case.
    Failed(CaseFailure),
}

/// A harness failure at either scope.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub(crate) enum HarnessFailure {
    /// One case could not be answered.
    #[error(transparent)]
    Case(#[from] CaseFailure),
    /// The whole batch could not be answered.
    #[error(transparent)]
    Batch(#[from] BatchFailure),
}

/// One answer or case failure for every requested case, by construction.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct BatchAnswers {
    outcomes: BTreeMap<CaseId, CaseOutcome>,
}

impl BatchAnswers {
    /// Builds an answer set by asking `outcome_for` once per batch entry.
    pub(crate) fn build(
        batch: &Batch,
        mut outcome_for: impl FnMut(&BatchEntry) -> CaseOutcome,
    ) -> Self {
        let outcomes = batch
            .entries()
            .iter()
            .map(|entry| (entry.id.clone(), outcome_for(entry)))
            .collect();
        Self { outcomes }
    }

    /// Marks every requested case with the same case failure.
    pub(crate) fn fail_all(batch: &Batch, failure: &CaseFailure) -> Self {
        Self::build(batch, |_| CaseOutcome::Failed(failure.clone()))
    }

    /// Returns one case's outcome.
    #[must_use]
    pub(crate) fn get(&self, id: &CaseId) -> Option<&CaseOutcome> { self.outcomes.get(id) }

    /// Reports whether any case outcome is a harness or oracle failure.
    #[must_use]
    pub(crate) fn has_failures(&self) -> bool {
        self.outcomes
            .values()
            .any(|outcome| matches!(outcome, CaseOutcome::Failed(_)))
    }

    /// Iterates over the outcomes keyed by case identifier.
    pub(crate) fn iter(&self) -> impl Iterator<Item = (&CaseId, &CaseOutcome)> {
        self.outcomes.iter()
    }
}

/// Driven port: obtain the oracle's answers for a batch of identified queries.
pub(crate) trait Oracle {
    /// Answers every requested case exactly once, or explains why the whole
    /// batch produced no answers.
    fn answer(&self, batch: &Batch) -> Result<BatchAnswers, BatchFailure>;
}

/// Whether a corpus case belongs to the compatibility claim or merely records
/// a Galen quirk.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Disposition {
    /// The form is named by the design and carries an author's prediction.
    Core,
    /// Anything else: recorded, reported, and excluded from agreement counts.
    Quirk,
}

/// Where a validation witness sits relative to the predicted range.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum WitnessClass {
    /// One pixel below the lower bound.
    BelowLower,
    /// Exactly on the lower bound.
    AtLower,
    /// Strictly inside the range.
    Inside,
    /// Exactly on the upper bound.
    AtUpper,
    /// One pixel above the upper bound.
    AboveUpper,
    /// The object does not exist.
    Absent,
    /// The object exists but is not displayed.
    NotDisplayed,
}

/// An author's prediction, written before the oracle is consulted.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub(crate) enum Prediction {
    /// The source parses, with this normalized structure.
    SyntaxAccepted {
        /// The predicted structure.
        structure: NormalizedStructure,
    },
    /// The source does not parse, at this line when known.
    SyntaxRejected {
        /// The predicted source line.
        line: Option<u32>,
    },
    /// The predicate has this structure and this witness class.
    Validation {
        /// The witness class of the observation.
        witness: WitnessClass,
        /// The predicted structure to evaluate.
        structure: NormalizedStructure,
    },
}

impl Prediction {
    /// Returns the predicted structure, when the prediction has one.
    #[must_use]
    pub(crate) const fn structure(&self) -> Option<&NormalizedStructure> {
        match self {
            Self::SyntaxAccepted { structure } | Self::Validation { structure, .. } => {
                Some(structure)
            }
            Self::SyntaxRejected { .. } => None,
        }
    }
}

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
