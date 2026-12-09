//! Interprets a finished child process as answers or a harness failure.
//!
//! The classifier is the only place that decides whether a set of process
//! facts contains an answer. Its central invariant is that a rejected input is
//! produced only from a response line that says `rejected` for that query:
//! timeouts, crashes, missing or duplicate lines, non-zero exits, and malformed
//! output never produce an answer of any kind. For every process outcome it
//! returns either one batch failure or exactly one outcome per requested case.

use std::collections::{BTreeMap, BTreeSet};

use serde::Deserialize;
use serde_json::Value;

use crate::domain::{
    Batch,
    BatchAnswers,
    BatchFailure,
    CaseFailure,
    CaseId,
    CaseOutcome,
    parse_answer,
};

/// How the child process ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ExitKind {
    /// The process exited with this status.
    Exited(i32),
    /// The process was terminated by a signal.
    Signalled,
}

impl ExitKind {
    /// Reports whether the process exited successfully.
    #[must_use]
    pub(crate) const fn is_success(self) -> bool { matches!(self, Self::Exited(0)) }

    /// Renders the exit kind for a failure detail.
    #[must_use]
    pub(crate) fn describe(self) -> String {
        match self {
            Self::Exited(code) => format!("exit status {code}"),
            Self::Signalled => "terminated by a signal".to_owned(),
        }
    }
}

/// What the child process did, before any interpretation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ProcessOutcome {
    /// Exit status or signal.
    pub(crate) status: ExitKind,
    /// Bytes of the response file that were read.
    pub(crate) response: Vec<u8>,
    /// A bounded tail of the child's standard error.
    pub(crate) stderr_tail: String,
    /// Whether the harness deadline expired.
    pub(crate) is_deadline_exceeded: bool,
    /// Whether the response exceeded the configured read limit.
    pub(crate) is_response_truncated: bool,
}

/// The response header echoed by the adapter.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub(crate) struct Header {
    /// The protocol version.
    pub(crate) protocol: String,
    /// The Galen artefact version.
    pub(crate) galen_version: String,
    /// The Java feature release.
    pub(crate) java_feature: u32,
    /// The full Java version string, informational.
    pub(crate) java_version: String,
    /// The Java vendor, informational.
    pub(crate) java_vendor: String,
    /// The effective Galen properties.
    pub(crate) properties: BTreeMap<String, String>,
    /// The effective locale.
    pub(crate) locale: String,
    /// The effective time zone.
    pub(crate) time_zone: String,
    /// The effective file encoding.
    pub(crate) encoding: String,
    /// The effective section filter, empty for this profile.
    pub(crate) section_filter: String,
}

#[derive(Deserialize)]
struct HeaderLine {
    #[serde(rename = "type")]
    line_type: String,
    #[serde(flatten)]
    header: Header,
}

#[derive(Deserialize)]
struct ResponseLine {
    #[serde(rename = "type")]
    line_type: String,
    #[serde(default)]
    id: Option<CaseId>,
    #[serde(default)]
    answer: Option<Value>,
}

/// Classifies one process outcome for a batch.
pub(crate) fn classify(
    outcome: &ProcessOutcome,
    batch: &Batch,
) -> Result<BatchAnswers, BatchFailure> {
    if outcome.is_deadline_exceeded {
        return Err(BatchFailure::OracleTimeout);
    }
    if !outcome.status.is_success() {
        return Err(BatchFailure::OracleCrash {
            in_progress: in_progress_from(&outcome.response),
            detail: format!(
                "{}; {}",
                outcome.status.describe(),
                bounded(&outcome.stderr_tail)
            ),
        });
    }
    if outcome.is_response_truncated {
        return Ok(BatchAnswers::fail_all(
            batch,
            &CaseFailure::ProtocolViolation {
                detail: "the response exceeded the configured read limit".to_owned(),
            },
        ));
    }
    let Ok(text) = std::str::from_utf8(&outcome.response) else {
        return Ok(BatchAnswers::fail_all(
            batch,
            &CaseFailure::ProtocolViolation {
                detail: "the response is not UTF-8".to_owned(),
            },
        ));
    };
    Ok(interpret(text, batch))
}

fn interpret(text: &str, batch: &Batch) -> BatchAnswers {
    let mut lines = text.lines().filter(|line| !line.trim().is_empty());
    let Some(first) = lines.next() else {
        return BatchAnswers::fail_all(
            batch,
            &CaseFailure::ProtocolViolation {
                detail: "the response has no header".to_owned(),
            },
        );
    };
    if let Err(detail) = parse_header(first) {
        return BatchAnswers::fail_all(batch, &CaseFailure::ProtocolViolation { detail });
    }
    let mut reader = ResponseReader::new(batch);
    for line in lines {
        if let Err(detail) = reader.push(line) {
            return BatchAnswers::fail_all(batch, &CaseFailure::ProtocolViolation { detail });
        }
    }
    if !reader.is_done() {
        return BatchAnswers::fail_all(
            batch,
            &CaseFailure::ProtocolViolation {
                detail: "the response has no done marker".to_owned(),
            },
        );
    }
    reader.finish()
}

fn parse_header(line: &str) -> Result<Header, String> {
    let parsed: HeaderLine = serde_json::from_str(line)
        .map_err(|error| format!("malformed response header: {error}"))?;
    if parsed.line_type != "header" {
        return Err(format!(
            "first response line is {:?}, not a header",
            parsed.line_type
        ));
    }
    Ok(parsed.header)
}

/// Parses a response header without interpreting answers.
pub(crate) fn parse_response_header(text: &str) -> Result<Header, String> {
    text.lines()
        .find(|line| !line.trim().is_empty())
        .ok_or_else(|| "the response has no header".to_owned())
        .and_then(parse_header)
}

struct ResponseReader<'a> {
    batch: &'a Batch,
    known: BTreeSet<&'a CaseId>,
    answers: BTreeMap<CaseId, CaseOutcome>,
    started: Option<CaseId>,
    seen_started: BTreeSet<CaseId>,
    is_done: bool,
}

impl<'a> ResponseReader<'a> {
    fn new(batch: &'a Batch) -> Self {
        Self {
            known: batch.entries().iter().map(|entry| &entry.id).collect(),
            batch,
            answers: BTreeMap::new(),
            started: None,
            seen_started: BTreeSet::new(),
            is_done: false,
        }
    }

    fn push(&mut self, line: &str) -> Result<(), String> {
        if self.is_done {
            return Err("response line after the done marker".to_owned());
        }
        let parsed: ResponseLine = serde_json::from_str(line)
            .map_err(|error| format!("malformed response line: {error}"))?;
        match parsed.line_type.as_str() {
            "started" => self.start(parsed.id),
            "answer" => self.answer(parsed.id, parsed.answer),
            "done" => {
                self.is_done = true;
                Ok(())
            }
            other => Err(format!("unknown response line type {other:?}")),
        }
    }

    fn start(&mut self, id: Option<CaseId>) -> Result<(), String> {
        let case_id = id.ok_or_else(|| "started line has no id".to_owned())?;
        if !self.known.contains(&case_id) {
            return Err(format!("started line names unknown case {case_id}"));
        }
        if self.started.is_some() {
            return Err("started line while another query is in progress".to_owned());
        }
        if self.answers.contains_key(&case_id) || !self.seen_started.insert(case_id.clone()) {
            return Err(format!("case {case_id} started twice"));
        }
        self.started = Some(case_id);
        Ok(())
    }

    fn answer(&mut self, id: Option<CaseId>, answer: Option<Value>) -> Result<(), String> {
        let case_id = id.ok_or_else(|| "answer line has no id".to_owned())?;
        let current = self
            .started
            .take()
            .ok_or_else(|| "answer line without a started line".to_owned())?;
        if case_id != current {
            return Err(format!(
                "answer for {case_id} while {current} was in progress"
            ));
        }
        let expected = self
            .batch
            .entries()
            .iter()
            .find(|entry| entry.id == case_id)
            .map(|entry| entry.query.answer_kind())
            .ok_or_else(|| format!("answer names unknown case {case_id}"))?;
        let value = answer.ok_or_else(|| "answer line carries no answer".to_owned())?;
        let outcome =
            parse_answer(&value, expected).map_err(|error| format!("case {case_id}: {error}"))?;
        if self.answers.insert(case_id.clone(), outcome).is_some() {
            return Err(format!("case {case_id} answered twice"));
        }
        Ok(())
    }

    const fn is_done(&self) -> bool { self.is_done }

    fn finish(self) -> BatchAnswers {
        let missing = self
            .batch
            .entries()
            .iter()
            .find(|entry| !self.answers.contains_key(&entry.id));
        if let Some(entry) = missing {
            return BatchAnswers::fail_all(
                self.batch,
                &CaseFailure::ProtocolViolation {
                    detail: format!("the response has no answer for case {}", entry.id),
                },
            );
        }
        BatchAnswers::build(self.batch, |entry| {
            self.answers.get(&entry.id).cloned().unwrap_or_else(|| {
                CaseOutcome::Failed(CaseFailure::ProtocolViolation {
                    detail: format!("the response has no answer for case {}", entry.id),
                })
            })
        })
    }
}

fn in_progress_from(response: &[u8]) -> Option<CaseId> {
    let text = std::str::from_utf8(response).ok()?;
    let mut started: Option<CaseId> = None;
    for line in text.lines() {
        let parsed: ResponseLine = serde_json::from_str(line).ok()?;
        match parsed.line_type.as_str() {
            "started" => started = parsed.id,
            "answer" => started = None,
            _ => {}
        }
    }
    started
}

fn bounded(text: &str) -> String {
    const LIMIT: usize = 4096;
    if text.len() <= LIMIT {
        return text.to_owned();
    }
    text.chars()
        .rev()
        .take(LIMIT)
        .collect::<String>()
        .chars()
        .rev()
        .collect()
}
