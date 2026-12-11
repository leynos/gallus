//! Queries, observations, and the batch that carries them.
//!
//! A query is one of two kinds: a syntax question, read either as a single
//! specification line or as a whole page specification, or a validation
//! question carrying one line and one canonical observation. A batch pairs
//! each query with a unique case identifier so every answer can be attributed.

use std::{collections::BTreeSet, fmt};

use serde::{Deserialize, Serialize, Serializer};
use thiserror::Error;

/// A stable identifier for one corpus case.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub(crate) struct CaseId(String);

impl CaseId {
    /// Wraps an identifier.
    #[must_use]
    pub(crate) fn new(value: impl Into<String>) -> Self { Self(value.into()) }

    /// Returns the identifier as text.
    #[must_use]
    pub(crate) fn as_str(&self) -> &str { &self.0 }
}

impl fmt::Display for CaseId {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

/// How a syntax query is read by Galen.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum SyntaxMode {
    /// One specification line, read with `SpecReader`.
    Line,
    /// A whole page specification, read with `PageSpecReader`.
    Page,
}

/// A source text asked of Galen's syntax reader.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct SyntaxQuery {
    /// The reading mode.
    pub(crate) mode: SyntaxMode,
    /// The source text.
    pub(crate) source: String,
}

/// One object's area in integer CSS pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Area {
    /// Left edge.
    pub(crate) left: i64,
    /// Top edge.
    pub(crate) top: i64,
    /// Width.
    pub(crate) width: i64,
    /// Height.
    pub(crate) height: i64,
}

/// The page double's view of one object.
///
/// `area` is present exactly when the object is present, so an absent object
/// cannot smuggle a stale rectangle into a measurement.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Observation {
    /// Whether the object exists in the document.
    pub(crate) present: bool,
    /// Whether the object is displayed.
    pub(crate) displayed: bool,
    /// The object's area, required when present and forbidden otherwise.
    pub(crate) area: Option<Area>,
}

impl Observation {
    /// Creates an observation of a present, displayed object.
    #[must_use]
    pub(crate) const fn displayed(area: Area) -> Self {
        Self {
            present: true,
            displayed: true,
            area: Some(area),
        }
    }

    /// Creates an observation of a present but hidden object.
    #[must_use]
    pub(crate) const fn hidden(area: Area) -> Self {
        Self {
            present: true,
            displayed: false,
            area: Some(area),
        }
    }

    /// Creates an observation of an absent object.
    #[must_use]
    pub(crate) const fn absent() -> Self {
        Self {
            present: false,
            displayed: false,
            area: None,
        }
    }

    /// Reports whether the observation is internally consistent.
    #[must_use]
    pub(crate) const fn is_consistent(&self) -> bool {
        self.present == self.area.is_some() && (self.present || !self.displayed)
    }
}

/// A specification line, an object name, and an observation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct ValidationQuery {
    /// The specification line.
    pub(crate) spec: String,
    /// The object under test.
    pub(crate) object: String,
    /// The page double's observation.
    pub(crate) observation: Observation,
}

/// One question asked of the oracle.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Query {
    /// A syntax question.
    Syntax(SyntaxQuery),
    /// A validation question.
    Validation(ValidationQuery),
}

/// The wire shape of a query, used only for serialization.
#[derive(Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
enum QueryWire {
    Syntax {
        mode: SyntaxMode,
        source: String,
    },
    Validate {
        spec: String,
        object: String,
        observation: Observation,
    },
}

impl From<&Query> for QueryWire {
    fn from(query: &Query) -> Self {
        match query {
            Query::Syntax(syntax) => Self::Syntax {
                mode: syntax.mode,
                source: syntax.source.clone(),
            },
            Query::Validation(validation) => Self::Validate {
                spec: validation.spec.clone(),
                object: validation.object.clone(),
                observation: validation.observation,
            },
        }
    }
}

impl From<QueryWire> for Query {
    fn from(wire: QueryWire) -> Self {
        match wire {
            QueryWire::Syntax { mode, source } => Self::Syntax(SyntaxQuery { mode, source }),
            QueryWire::Validate {
                spec,
                object,
                observation,
            } => Self::Validation(ValidationQuery {
                spec,
                object,
                observation,
            }),
        }
    }
}

impl Serialize for Query {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        QueryWire::from(self).serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for Query {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        QueryWire::deserialize(deserializer).map(Self::from)
    }
}

impl Query {
    /// Reports the answer kind this query expects.
    #[must_use]
    pub(crate) const fn answer_kind(&self) -> AnswerKind {
        match self {
            Self::Syntax(_) => AnswerKind::Syntax,
            Self::Validation(_) => AnswerKind::Validation,
        }
    }

    /// Serializes the query to canonical JSON bytes.
    ///
    /// `QueryWire` declares its fields in a fixed order and holds no maps, so
    /// the encoding is deterministic for a given query.
    pub(crate) fn canonical_bytes(&self) -> Result<Vec<u8>, serde_json::Error> {
        serde_json::to_vec(self)
    }
}

/// Which family of answer a query expects.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum AnswerKind {
    /// A syntax answer.
    Syntax,
    /// A validation answer.
    Validation,
}

/// One identified query in a batch.
#[derive(Debug, Clone)]
pub(crate) struct BatchEntry {
    /// The case identifier.
    pub(crate) id: CaseId,
    /// The query.
    pub(crate) query: Query,
}

/// Why a batch could not be formed.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub(crate) enum BatchError {
    /// The same case identifier appeared twice.
    #[error("duplicate case identifier in batch: {0}")]
    DuplicateId(CaseId),
}

/// A list of identified queries with unique identifiers.
#[derive(Debug, Clone)]
pub(crate) struct Batch {
    entries: Vec<BatchEntry>,
}

impl Batch {
    /// Builds a batch, refusing duplicate identifiers.
    pub(crate) fn new(entries: Vec<BatchEntry>) -> Result<Self, BatchError> {
        let mut seen: BTreeSet<&CaseId> = BTreeSet::new();
        for entry in &entries {
            if !seen.insert(&entry.id) {
                return Err(BatchError::DuplicateId(entry.id.clone()));
            }
        }
        Ok(Self { entries })
    }

    /// Returns the batch entries in request order.
    #[must_use]
    pub(crate) fn entries(&self) -> &[BatchEntry] { &self.entries }
}
