//! The pure domain of the conformance harness.
//!
//! These types know nothing about Java, files, clocks, or processes. They are
//! grouped by concern: [`query`](crate::query) holds the questions and their
//! observations, while [`answer`](crate::answer) holds answers, the ways an
//! answer can be absent, and the authors' pre-oracle predictions. This module
//! re-exports them so callers can reason about the domain as one surface.

pub(crate) use crate::{
    answer::{
        BatchAnswers,
        BatchFailure,
        CaseFailure,
        CaseOutcome,
        Diagnostic,
        Disposition,
        FailureReason,
        HarnessFailure,
        Oracle,
        OracleAnswer,
        Prediction,
        SyntaxAnswer,
        ValidationAnswer,
        WitnessClass,
        outcome_value,
        parse_answer,
    },
    query::{
        AnswerKind,
        Area,
        Batch,
        BatchEntry,
        BatchError,
        CaseId,
        Observation,
        Query,
        SyntaxMode,
        SyntaxQuery,
        ValidationQuery,
    },
};
