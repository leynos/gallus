//! The oracle port backed by committed expected answers.
//!
//! This adapter is the Java-free tier: it replays what the recorder wrote, so
//! ordinary gates can compare a candidate against the pinned Galen answers on
//! a machine with no JDK. It never writes and never invents an answer for a
//! case the corpus does not cover.

use std::collections::BTreeMap;

use crate::{
    corpus::Corpus,
    domain::{Batch, BatchAnswers, BatchFailure, CaseFailure, CaseId, CaseOutcome, Oracle},
};

/// An oracle whose answers are the committed recorded outcomes.
#[derive(Debug, Clone)]
pub(crate) struct RecordedOracle {
    answers: BTreeMap<CaseId, CaseOutcome>,
}

impl RecordedOracle {
    /// Builds an adapter over an explicit answer map.
    #[must_use]
    pub(crate) const fn new(answers: BTreeMap<CaseId, CaseOutcome>) -> Self { Self { answers } }

    /// Builds an adapter from a verified corpus.
    #[must_use]
    pub(crate) fn from_corpus(corpus: &Corpus) -> Self { Self::new(corpus.recorded_answers()) }
}

impl Oracle for RecordedOracle {
    fn answer(&self, batch: &Batch) -> Result<BatchAnswers, BatchFailure> {
        Ok(BatchAnswers::build(batch, |entry| {
            self.answers.get(&entry.id).cloned().unwrap_or_else(|| {
                CaseOutcome::Failed(CaseFailure::ProtocolViolation {
                    detail: format!("the recorded corpus has no answer for case {}", entry.id),
                })
            })
        }))
    }
}

#[cfg(test)]
mod tests {
    //! Replay tests for the recorded oracle.

    use std::collections::BTreeMap;

    use super::RecordedOracle;
    use crate::{
        domain::{
            Batch,
            BatchAnswers,
            BatchEntry,
            CaseId,
            CaseOutcome,
            Diagnostic,
            Oracle,
            Query,
            SyntaxAnswer,
            SyntaxMode,
            SyntaxQuery,
        },
        test_support::required,
    };

    fn batch(ids: &[&str]) -> Batch {
        required(Batch::new(
            ids.iter()
                .map(|id| BatchEntry {
                    id: CaseId::new(*id),
                    query: Query::Syntax(SyntaxQuery {
                        mode: SyntaxMode::Line,
                        source: "width 240 to 720 px".to_owned(),
                    }),
                })
                .collect(),
        ))
    }

    #[test]
    fn recorded_answers_are_replayed_by_identifier() {
        let mut answers = BTreeMap::new();
        answers.insert(
            CaseId::new("case-1"),
            CaseOutcome::Answered(crate::domain::OracleAnswer::Syntax(
                SyntaxAnswer::Rejected {
                    diagnostic: Diagnostic::new(None, "bad"),
                },
            )),
        );
        let oracle = RecordedOracle::new(answers);
        let result: BatchAnswers = oracle
            .answer(&batch(&["case-1"]))
            .unwrap_or_else(|error| panic!("recorded oracle should answer: {error}"));
        assert!(
            matches!(
                result.get(&CaseId::new("case-1")),
                Some(CaseOutcome::Answered(_))
            ),
            "the recorded case should produce its answer"
        );
    }

    #[test]
    fn a_case_outside_the_record_is_a_protocol_violation() {
        let oracle = RecordedOracle::new(BTreeMap::new());
        let result = oracle
            .answer(&batch(&["missing"]))
            .unwrap_or_else(|error| panic!("the adapter should stay total: {error}"));
        assert!(
            matches!(
                result.get(&CaseId::new("missing")),
                Some(CaseOutcome::Failed(_))
            ),
            "a missing record must never become an answer"
        );
    }
}
