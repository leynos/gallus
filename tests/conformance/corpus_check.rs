//! Corpus integrity rules and their errors.
//!
//! These checks decide whether the committed corpus is trustworthy. They are
//! deliberately strict: a duplicate identifier, a missing or orphan expected
//! record, an absent licence, a core case without a prediction, a prediction
//! for the wrong query family, an inconsistent observation, or a mismatched
//! query digest is a corpus error that fails the run.

use std::collections::{BTreeMap, BTreeSet};

use thiserror::Error;

use crate::{
    corpus::{Case, ExpectedRecord, Modelling, Origin},
    domain::{AnswerKind, CaseId, CaseOutcome, Disposition, Prediction, Query},
    manifest::sha256_hex,
    wire::parse_answer,
};

/// Why the corpus could not be loaded or trusted.
#[derive(Debug, Error)]
pub(crate) enum CorpusError {
    /// A corpus file could not be read.
    #[error("cannot read {path}: {source}")]
    Io {
        /// The relative path.
        path: String,
        /// The underlying error.
        #[source]
        source: std::io::Error,
    },
    /// A corpus file is not valid JSON for its schema.
    #[error("invalid JSON in {path}: {message}")]
    Json {
        /// The relative path.
        path: String,
        /// The parser's message.
        message: String,
    },
    /// The case and expected file sets differ.
    #[error("case and expected file sets differ: {detail}")]
    FileSetMismatch {
        /// A description of the difference.
        detail: String,
    },
    /// The manifest names a different format.
    #[error("corpus format is {found}, expected {expected}")]
    FormatMismatch {
        /// The format found.
        found: String,
        /// The format required.
        expected: String,
    },
    /// The manifest names a different compatibility profile.
    #[error("corpus profile is {found}, expected {expected}")]
    ProfileMismatch {
        /// The profile found.
        found: String,
        /// The profile required.
        expected: String,
    },
    /// The committed pin no longer matches the repository.
    #[error("the corpus pin does not match the repository: {detail}")]
    PinMismatch {
        /// What differed.
        detail: String,
    },
    /// Two cases share an identifier.
    #[error("duplicate case identifier: {0}")]
    DuplicateCase(CaseId),
    /// A case has no expected record.
    #[error("case {0} has no expected record")]
    MissingExpected(CaseId),
    /// An expected record has no case.
    #[error("expected record {0} has no case")]
    OrphanExpected(CaseId),
    /// A case lacks an origin.
    #[error("case {0} has no usable origin")]
    MissingOrigin(CaseId),
    /// A case lacks a licence.
    #[error("case {0} has no licence")]
    MissingLicence(CaseId),
    /// A case has an empty or whitespace-bearing tag.
    #[error("case {0} has an invalid tag")]
    InvalidTag(CaseId),
    /// A core case lacks a prediction.
    #[error("core case {0} has no prediction")]
    MissingPrediction(CaseId),
    /// A quirk carries a prediction.
    #[error("quirk case {0} must not carry a prediction")]
    UnexpectedPrediction(CaseId),
    /// A prediction belongs to the other query family.
    #[error("case {0} has a prediction for the other query family")]
    PredictionMismatch(CaseId),
    /// An observation is internally inconsistent.
    #[error("case {0} has an inconsistent observation")]
    InvalidObservation(CaseId),
    /// A syntax case is marked unmodelled.
    #[error("case {0} marks a non-validation case as unmodelled")]
    InvalidModelling(CaseId),
    /// A quarantined case has no reason.
    #[error("quarantined case {0} has no reason")]
    MissingQuarantineReason(CaseId),
    /// A normally answered case is quarantined.
    #[error("case {0} answers normally and must not be quarantined")]
    UnexpectedQuarantine(CaseId),
    /// An expected record matches a different query.
    #[error("expected record {0} does not match its case's query digest")]
    QueryDigestMismatch(CaseId),
    /// An expected answer is not valid for its query.
    #[error("expected answer for {id} is invalid: {detail}")]
    InvalidAnswer {
        /// The case identifier.
        id: CaseId,
        /// The parser's message.
        detail: String,
    },
    /// The seal has no entry for a file.
    #[error("the corpus seal has no entry for {0}")]
    MissingSealEntry(String),
    /// The seal names a file that is not present.
    #[error("the corpus seal names an unknown file {0}")]
    UnexpectedSealEntry(String),
    /// A sealed file changed.
    #[error("the corpus seal for {path} is broken: recorded {recorded}, actual {actual}")]
    BrokenSeal {
        /// The relative path.
        path: String,
        /// The recorded digest.
        recorded: String,
        /// The digest of the file as found.
        actual: String,
    },
}

pub(crate) fn validate_cases(cases: &[Case]) -> Result<(), CorpusError> {
    let mut seen = BTreeSet::new();
    for case in cases {
        if !seen.insert(case.id.clone()) {
            return Err(CorpusError::DuplicateCase(case.id.clone()));
        }
        validate_case(case)?;
    }
    Ok(())
}

fn validate_case(case: &Case) -> Result<(), CorpusError> {
    validate_origin(case)?;
    validate_licence(case)?;
    validate_tags(case)?;
    validate_prediction(case)?;
    validate_observation(case)?;
    validate_modelling(case)?;
    validate_quarantine_field(case)?;
    Ok(())
}

fn validate_origin(case: &Case) -> Result<(), CorpusError> {
    if origin_is_present(&case.origin) {
        Ok(())
    } else {
        Err(CorpusError::MissingOrigin(case.id.clone()))
    }
}

fn validate_licence(case: &Case) -> Result<(), CorpusError> {
    if case.licence.trim().is_empty() {
        Err(CorpusError::MissingLicence(case.id.clone()))
    } else {
        Ok(())
    }
}

fn validate_tags(case: &Case) -> Result<(), CorpusError> {
    let has_invalid_tag = case
        .tags
        .iter()
        .any(|tag| tag.trim().is_empty() || tag.contains(' '));
    if has_invalid_tag {
        Err(CorpusError::InvalidTag(case.id.clone()))
    } else {
        Ok(())
    }
}

fn validate_observation(case: &Case) -> Result<(), CorpusError> {
    if let Query::Validation(query) = &case.query
        && !query.observation.is_consistent()
    {
        return Err(CorpusError::InvalidObservation(case.id.clone()));
    }
    Ok(())
}

fn validate_modelling(case: &Case) -> Result<(), CorpusError> {
    if case.modelling == Modelling::Unmodelled && case.query.answer_kind() != AnswerKind::Validation
    {
        return Err(CorpusError::InvalidModelling(case.id.clone()));
    }
    Ok(())
}

fn validate_quarantine_field(case: &Case) -> Result<(), CorpusError> {
    if matches!(case.quarantine.as_deref(), Some(reason) if reason.trim().is_empty()) {
        return Err(CorpusError::MissingQuarantineReason(case.id.clone()));
    }
    Ok(())
}

fn origin_is_present(origin: &Origin) -> bool {
    match origin {
        Origin::Synthetic => true,
        Origin::Upstream {
            repository,
            commit,
            path,
            changes,
        } => [repository, commit, path, changes]
            .iter()
            .all(|field| !field.trim().is_empty()),
    }
}

fn validate_prediction(case: &Case) -> Result<(), CorpusError> {
    match (case.disposition, &case.prediction) {
        (Disposition::Core, None) => Err(CorpusError::MissingPrediction(case.id.clone())),
        (Disposition::Quirk, Some(_)) => Err(CorpusError::UnexpectedPrediction(case.id.clone())),
        (Disposition::Core, Some(prediction)) => {
            let matches = match (prediction, &case.query) {
                (
                    Prediction::SyntaxAccepted { .. } | Prediction::SyntaxRejected { .. },
                    Query::Syntax(_),
                )
                | (Prediction::Validation { .. }, Query::Validation(_)) => true,
                (
                    Prediction::SyntaxAccepted { .. } | Prediction::SyntaxRejected { .. },
                    Query::Validation(_),
                )
                | (Prediction::Validation { .. }, Query::Syntax(_)) => false,
            };
            if matches {
                Ok(())
            } else {
                Err(CorpusError::PredictionMismatch(case.id.clone()))
            }
        }
        (Disposition::Quirk, None) => Ok(()),
    }
}

pub(crate) fn validate_expected(
    cases: &[Case],
    expected: &[ExpectedRecord],
) -> Result<BTreeMap<CaseId, CaseOutcome>, CorpusError> {
    let by_id: BTreeMap<&CaseId, &Case> = cases.iter().map(|case| (&case.id, case)).collect();
    let mut seen = BTreeSet::new();
    let mut answers = BTreeMap::new();
    for record in expected {
        let outcome = validate_record(record, &by_id, &mut seen)?;
        answers.insert(record.id.clone(), outcome);
    }
    check_every_case_expected(cases, &seen)?;
    Ok(answers)
}

fn validate_record(
    record: &ExpectedRecord,
    by_id: &BTreeMap<&CaseId, &Case>,
    seen: &mut BTreeSet<CaseId>,
) -> Result<CaseOutcome, CorpusError> {
    if !seen.insert(record.id.clone()) {
        return Err(CorpusError::DuplicateCase(record.id.clone()));
    }
    let case = by_id
        .get(&record.id)
        .ok_or_else(|| CorpusError::OrphanExpected(record.id.clone()))?;
    check_query_digest(case, record)?;
    parse_outcome(case, record)
}

fn check_query_digest(case: &Case, record: &ExpectedRecord) -> Result<(), CorpusError> {
    let canonical = case
        .query
        .canonical_bytes()
        .map_err(|error| CorpusError::Json {
            path: record.id.to_string(),
            message: error.to_string(),
        })?;
    if sha256_hex(&canonical) != record.query_sha256 {
        return Err(CorpusError::QueryDigestMismatch(record.id.clone()));
    }
    Ok(())
}

fn parse_outcome(case: &Case, record: &ExpectedRecord) -> Result<CaseOutcome, CorpusError> {
    let outcome = parse_answer(&record.answer, case.query.answer_kind()).map_err(|detail| {
        CorpusError::InvalidAnswer {
            id: record.id.clone(),
            detail,
        }
    })?;
    validate_quarantine(case, &outcome)?;
    Ok(outcome)
}

fn check_every_case_expected(cases: &[Case], seen: &BTreeSet<CaseId>) -> Result<(), CorpusError> {
    cases
        .iter()
        .find(|case| !seen.contains(&case.id))
        .map_or(Ok(()), |case| {
            Err(CorpusError::MissingExpected(case.id.clone()))
        })
}

fn validate_quarantine(case: &Case, outcome: &CaseOutcome) -> Result<(), CorpusError> {
    match (&case.quarantine, outcome) {
        (Some(reason), _) if reason.trim().is_empty() => {
            Err(CorpusError::MissingQuarantineReason(case.id.clone()))
        }
        (Some(_), CaseOutcome::Failed(_)) | (None, CaseOutcome::Answered(_)) => Ok(()),
        (Some(_), CaseOutcome::Answered(_)) | (None, CaseOutcome::Failed(_)) => {
            Err(CorpusError::UnexpectedQuarantine(case.id.clone()))
        }
    }
}
