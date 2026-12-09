//! The candidate port and the prediction-backed test candidates.
//!
//! A candidate says what it recognizes and what it evaluates. The reference
//! candidate is built from the corpus authors' predictions, which were written
//! without consulting the oracle's answers for the same case. The other
//! candidates are deliberate negative controls: one accepts every source, one
//! flips an inclusive upper bound in its recognition result, and the mutant
//! family evaluates with an inclusive bound treated as exclusive.

use std::collections::BTreeMap;

use crate::{
    domain::{
        Diagnostic,
        Prediction,
        Query,
        SyntaxAnswer,
        SyntaxQuery,
        ValidationAnswer,
        ValidationQuery,
    },
    model::{self, Inclusivity},
    structure::NormalizedStructure,
};

/// What a candidate implementation says.
pub(crate) trait Candidate {
    /// Recognizes a source text.
    fn recognize(&self, query: &SyntaxQuery) -> SyntaxAnswer;

    /// Evaluates a validation query.
    fn evaluate(&self, query: &ValidationQuery) -> ValidationAnswer;
}

/// Predictions indexed by the canonical form of their query.
///
/// The candidate port receives only the query, so its lookup key must be
/// derivable from the query alone. The key is the deterministic JSON encoding
/// of the typed query; the corpus uses the same encoding for membership.
#[derive(Debug, Clone, Default)]
pub(crate) struct Predictions {
    syntax: BTreeMap<String, Prediction>,
    validation: BTreeMap<String, Prediction>,
}

impl Predictions {
    /// Indexes predictions by their query.
    #[must_use]
    pub(crate) fn from_pairs<'a>(
        pairs: impl IntoIterator<Item = (&'a Query, &'a Prediction)>,
    ) -> Self {
        let mut syntax = BTreeMap::new();
        let mut validation = BTreeMap::new();
        for (query, prediction) in pairs {
            match query {
                Query::Syntax(syntax_query) => {
                    syntax.insert(syntax_key(syntax_query), prediction.clone());
                }
                Query::Validation(validation_query) => {
                    validation.insert(validation_key(validation_query), prediction.clone());
                }
            }
        }
        Self { syntax, validation }
    }

    /// Returns the number of indexed predictions.
    #[must_use]
    pub(crate) fn len(&self) -> usize { self.syntax.len() + self.validation.len() }
}

/// The canonical lookup key for a syntax query.
fn syntax_key(query: &SyntaxQuery) -> String {
    // Serializing these plain structs cannot fail; the fallback only keeps the
    // function total without hiding an error path that no caller could act on.
    serde_json::to_string(query).unwrap_or_default()
}

/// The canonical lookup key for a validation query.
fn validation_key(query: &ValidationQuery) -> String {
    serde_json::to_string(query).unwrap_or_default()
}

/// The behaviour of a prediction-backed candidate.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CandidateMode {
    /// Follow the predictions exactly.
    Reference,
    /// Evaluate with an inclusive upper bound treated as exclusive.
    ExclusiveUpper,
    /// Evaluate with an inclusive lower bound treated as exclusive.
    ExclusiveLower,
    /// Apply both bound mutations.
    ExclusiveBoth,
    /// Recognize every source as accepted, keeping predicted structures where
    /// one exists.
    AcceptEverything,
    /// Recognize predicted structures with every inclusive upper bound made
    /// exclusive.
    FlipUpperInclusive,
}

impl CandidateMode {
    const fn inclusivity(self) -> Inclusivity {
        match self {
            Self::ExclusiveUpper => Inclusivity::ExclusiveUpper,
            Self::ExclusiveLower => Inclusivity::ExclusiveLower,
            Self::ExclusiveBoth => Inclusivity::ExclusiveBoth,
            Self::Reference | Self::AcceptEverything | Self::FlipUpperInclusive => {
                Inclusivity::AsWritten
            }
        }
    }
}

/// A candidate backed by the corpus authors' predictions.
#[derive(Debug, Clone)]
pub(crate) struct PredictionCandidate {
    predictions: Predictions,
    mode: CandidateMode,
}

impl PredictionCandidate {
    /// Builds a candidate in the requested mode.
    #[must_use]
    pub(crate) const fn new(predictions: Predictions, mode: CandidateMode) -> Self {
        Self { predictions, mode }
    }

    fn syntax_prediction(&self, query: &SyntaxQuery) -> Option<&Prediction> {
        self.predictions.syntax.get(&syntax_key(query))
    }

    fn validation_prediction(&self, query: &ValidationQuery) -> Option<&Prediction> {
        self.predictions.validation.get(&validation_key(query))
    }
}

impl Candidate for PredictionCandidate {
    fn recognize(&self, query: &SyntaxQuery) -> SyntaxAnswer {
        match self.syntax_prediction(query) {
            Some(Prediction::SyntaxAccepted { structure }) => SyntaxAnswer::Accepted {
                structure: self.recognized_structure(structure),
            },
            Some(Prediction::SyntaxRejected { .. } | Prediction::Validation { .. }) | None
                if self.mode == CandidateMode::AcceptEverything =>
            {
                SyntaxAnswer::Accepted {
                    structure: NormalizedStructure::Visible,
                }
            }
            Some(Prediction::SyntaxRejected { line }) => SyntaxAnswer::Rejected {
                diagnostic: Diagnostic::new(*line, "predicted rejection"),
            },
            Some(Prediction::Validation { .. }) | None => SyntaxAnswer::Rejected {
                diagnostic: Diagnostic::new(None, "no syntax prediction"),
            },
        }
    }

    fn evaluate(&self, query: &ValidationQuery) -> ValidationAnswer {
        match self.validation_prediction(query) {
            Some(Prediction::Validation { structure, .. }) => {
                model::evaluate(structure, &query.observation, self.mode.inclusivity())
                    .unwrap_or_else(|_| ValidationAnswer::Rejected {
                        diagnostic: Diagnostic::new(None, "unmodelled prediction"),
                    })
            }
            Some(_) | None => ValidationAnswer::Rejected {
                diagnostic: Diagnostic::new(None, "no validation prediction"),
            },
        }
    }
}

impl PredictionCandidate {
    fn recognized_structure(&self, structure: &NormalizedStructure) -> NormalizedStructure {
        match self.mode {
            CandidateMode::FlipUpperInclusive => {
                model::with_exclusive_bound(structure, Inclusivity::ExclusiveUpper)
            }
            CandidateMode::Reference
            | CandidateMode::ExclusiveUpper
            | CandidateMode::ExclusiveLower
            | CandidateMode::ExclusiveBoth
            | CandidateMode::AcceptEverything => structure.clone(),
        }
    }
}
