//! Acceptance evidence over the committed corpus.
//!
//! The reference candidate is built from the authors' predictions, so its
//! agreement with the recorded answers is evidence from two independent
//! sources. The wrong candidates have exactly predictable footprints: the
//! exclusive-bound mutants disagree where an inclusive bound is met, the
//! accept-everything candidate disagrees on every rejected source, and the
//! flipped-flag candidate disagrees on every accepted dimension with an upper
//! bound.

use std::{collections::BTreeSet, error::Error};

use crate::{
    candidate::{Candidate, CandidateMode, PredictionCandidate, Predictions},
    compare::{DiscrepancyKind, compare},
    corpus::{Case, Corpus, Modelling, default_corpus_root},
    domain::{
        CaseId,
        CaseOutcome,
        Oracle,
        OracleAnswer,
        Prediction,
        Query,
        SyntaxAnswer,
        ValidationAnswer,
    },
    recorded::RecordedOracle,
    report::{Exclusion, Partition, Report, ReportEntry},
    structure::{Axis, NormalizedStructure},
};

pub(crate) fn load() -> Result<Corpus, Box<dyn Error>> {
    Ok(load_corpus_at(&default_corpus_root())?)
}

pub(crate) fn load_corpus_at(
    root: &camino::Utf8Path,
) -> Result<Corpus, crate::corpus::CorpusError> {
    Corpus::load(root)
}

fn predictions(corpus: &Corpus) -> Predictions {
    Predictions::from_pairs(corpus.cases.iter().filter_map(|case| {
        case.prediction
            .as_ref()
            .map(|prediction| (&case.query, prediction))
    }))
}

fn candidate(corpus: &Corpus, mode: CandidateMode) -> PredictionCandidate {
    PredictionCandidate::new(predictions(corpus), mode)
}

fn candidate_answer(candidate: &dyn Candidate, query: &Query) -> OracleAnswer {
    match query {
        Query::Syntax(syntax) => OracleAnswer::Syntax(candidate.recognize(syntax)),
        Query::Validation(validation) => OracleAnswer::Validation(candidate.evaluate(validation)),
    }
}

fn accepted_outcome(outcome: &CaseOutcome) -> bool {
    matches!(
        outcome,
        CaseOutcome::Answered(
            OracleAnswer::Syntax(SyntaxAnswer::Accepted { .. })
                | OracleAnswer::Validation(
                    ValidationAnswer::Passed | ValidationAnswer::Failed { .. }
                )
        )
    )
}

fn accepted_answer(answer: &OracleAnswer) -> bool {
    matches!(
        answer,
        OracleAnswer::Syntax(SyntaxAnswer::Accepted { .. })
            | OracleAnswer::Validation(ValidationAnswer::Passed | ValidationAnswer::Failed { .. })
    )
}

fn partitions(case: &Case, outcome: &CaseOutcome) -> BTreeSet<Partition> {
    let mut partitions = BTreeSet::new();
    if case.is_excluded() {
        return partitions;
    }
    match outcome {
        CaseOutcome::Answered(OracleAnswer::Syntax(SyntaxAnswer::Accepted { .. })) => {
            partitions.insert(Partition::AcceptedSyntax);
            partitions.insert(Partition::Structure);
        }
        CaseOutcome::Answered(OracleAnswer::Syntax(SyntaxAnswer::Rejected { .. })) => {
            partitions.insert(Partition::RejectedSyntax);
        }
        CaseOutcome::Answered(OracleAnswer::Validation(ValidationAnswer::Passed)) => {
            partitions.insert(Partition::PassingSemantics);
        }
        CaseOutcome::Answered(OracleAnswer::Validation(ValidationAnswer::Failed { .. })) => {
            partitions.insert(Partition::FailingSemantics);
        }
        CaseOutcome::Answered(OracleAnswer::Validation(ValidationAnswer::Rejected { .. }))
        | CaseOutcome::Failed(_) => {}
    }
    if matches!(
        outcome,
        CaseOutcome::Answered(OracleAnswer::Validation(
            ValidationAnswer::Passed | ValidationAnswer::Failed { .. }
        ))
    ) && matches!(
        case.prediction.as_ref().and_then(Prediction::structure),
        Some(NormalizedStructure::Visible)
    ) {
        partitions.insert(Partition::Visible);
    }
    partitions
}

fn exclusion_for(case: &Case) -> Exclusion {
    if case.quarantine.is_some() {
        Exclusion::Quarantined
    } else if case.modelling == Modelling::Unmodelled {
        Exclusion::Unmodelled
    } else {
        Exclusion::Included
    }
}

fn entries(corpus: &Corpus, candidate: &dyn Candidate) -> Result<Vec<ReportEntry>, Box<dyn Error>> {
    let batch = corpus.batch()?;
    let answers = RecordedOracle::from_corpus(corpus).answer(&batch)?;
    let mut entries = Vec::new();
    for case in &corpus.cases {
        let outcome = answers.get(&case.id).ok_or_else(|| {
            std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                format!("no recorded answer for case {}", case.id),
            )
        })?;
        if case.is_excluded() {
            entries.push(ReportEntry {
                id: case.id.clone(),
                disposition: case.disposition,
                exclusion: exclusion_for(case),
                partitions: BTreeSet::new(),
                comparison: None,
                oracle_accepted: false,
                candidate_accepted: false,
                answer_kind: case.query.answer_kind(),
            });
            continue;
        }
        let answer = candidate_answer(candidate, &case.query);
        entries.push(ReportEntry {
            id: case.id.clone(),
            disposition: case.disposition,
            exclusion: Exclusion::Included,
            partitions: partitions(case, outcome),
            comparison: Some(compare(&case.query, outcome, &answer)),
            oracle_accepted: accepted_outcome(outcome),
            candidate_accepted: accepted_answer(&answer),
            answer_kind: case.query.answer_kind(),
        });
    }
    Ok(entries)
}

pub(crate) fn build_report(corpus: &Corpus, mode: CandidateMode) -> Result<Report, Box<dyn Error>> {
    let candidate = candidate(corpus, mode);
    Ok(Report::from_entries(&entries(corpus, &candidate)?))
}

pub(crate) fn discrepancy_ids(report: &Report, kind: DiscrepancyKind) -> BTreeSet<CaseId> {
    report
        .discrepancies
        .iter()
        .filter(|(_, found)| *found == kind)
        .map(|(id, _)| id.clone())
        .collect()
}

pub(crate) fn measured(case: &Case, axis: Axis) -> Option<i64> {
    let Query::Validation(query) = &case.query else {
        return None;
    };
    let area = query.observation.area?;
    Some(match axis {
        Axis::Width => area.width,
        Axis::Height => area.height,
    })
}

pub(crate) fn predicted_range(case: &Case) -> Option<&crate::structure::RangeStructure> {
    case.prediction
        .as_ref()
        .and_then(Prediction::structure)
        .and_then(NormalizedStructure::range)
}

fn meets_inclusive_upper(case: &Case) -> bool {
    let Some(range) = predicted_range(case) else {
        return false;
    };
    let Some(upper) = range.upper.as_ref().filter(|bound| bound.inclusive) else {
        return false;
    };
    let Some(value) = upper.integer_value() else {
        return false;
    };
    let Some(axis) = case
        .prediction
        .as_ref()
        .and_then(Prediction::structure)
        .and_then(NormalizedStructure::axis)
    else {
        return false;
    };
    measured(case, axis) == Some(value)
}

fn meets_inclusive_lower(case: &Case) -> bool {
    let Some(range) = predicted_range(case) else {
        return false;
    };
    let Some(lower) = range.lower.as_ref().filter(|bound| bound.inclusive) else {
        return false;
    };
    let Some(value) = lower.integer_value() else {
        return false;
    };
    let Some(axis) = case
        .prediction
        .as_ref()
        .and_then(Prediction::structure)
        .and_then(NormalizedStructure::axis)
    else {
        return false;
    };
    measured(case, axis) == Some(value)
}

fn core_modelled(corpus: &Corpus) -> impl Iterator<Item = &Case> {
    corpus.cases.iter().filter(|case| !case.is_excluded())
}

pub(crate) fn expected_at_upper(corpus: &Corpus) -> BTreeSet<CaseId> {
    core_modelled(corpus)
        .filter(|case| meets_inclusive_upper(case))
        .map(|case| case.id.clone())
        .collect()
}

pub(crate) fn expected_at_lower(corpus: &Corpus) -> BTreeSet<CaseId> {
    core_modelled(corpus)
        .filter(|case| meets_inclusive_lower(case))
        .map(|case| case.id.clone())
        .collect()
}

pub(crate) fn expected_rejected_syntax(corpus: &Corpus) -> BTreeSet<CaseId> {
    core_modelled(corpus)
        .filter(|case| matches!(case.query, Query::Syntax(_)))
        .filter(|case| {
            matches!(
                corpus.answer(&case.id),
                Some(CaseOutcome::Answered(OracleAnswer::Syntax(
                    SyntaxAnswer::Rejected { .. }
                )))
            )
        })
        .map(|case| case.id.clone())
        .collect()
}

pub(crate) fn expected_flipped_upper(corpus: &Corpus) -> BTreeSet<CaseId> {
    core_modelled(corpus)
        .filter(|case| matches!(case.query, Query::Syntax(_)))
        .filter(|case| {
            matches!(
                corpus.answer(&case.id),
                Some(CaseOutcome::Answered(OracleAnswer::Syntax(
                    SyntaxAnswer::Accepted { .. }
                )))
            )
        })
        .filter(|case| {
            predicted_range(case)
                .and_then(|range| range.upper.as_ref())
                .is_some_and(|bound| bound.inclusive)
        })
        .map(|case| case.id.clone())
        .collect()
}
