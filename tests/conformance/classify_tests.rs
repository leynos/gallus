//! Unit tests for the process-outcome classifier.
//!
//! Each row states a process outcome and the answer or failure it must
//! produce. The table deliberately includes every exit status, a deadline, a
//! truncated response, and malformed response lines.

use std::fmt::Write as _;

use rstest::rstest;
use serde_json::json;

use crate::{
    classify::{ExitKind, ProcessOutcome, classify},
    domain::{Batch, BatchEntry, BatchFailure, CaseFailure, CaseOutcome, Query},
    test_support::required,
};

pub(crate) fn batch() -> Batch {
    required(Batch::new(vec![
        BatchEntry {
            id: crate::domain::CaseId::new("syntax"),
            query: Query::Syntax(crate::domain::SyntaxQuery {
                mode: crate::domain::SyntaxMode::Line,
                source: "width 240 to 720 px".to_owned(),
            }),
        },
        BatchEntry {
            id: crate::domain::CaseId::new("validation"),
            query: Query::Validation(crate::domain::ValidationQuery {
                spec: "width 240 to 720 px".to_owned(),
                object: "object".to_owned(),
                observation: crate::domain::Observation::absent(),
            }),
        },
    ]))
}

pub(crate) fn header() -> String {
    json!({
        "type": "header",
        "protocol": "gallus.oracle-protocol/1",
        "galen_version": "2.4.4",
        "java_feature": 21,
        "java_version": "21.0.13.1",
        "java_vendor": "Red Hat, Inc.",
        "properties": {"galen.range.approximation": "2"},
        "locale": "en_GB",
        "time_zone": "UTC",
        "encoding": "UTF-8",
        "section_filter": ""
    })
    .to_string()
}

#[expect(
    clippy::needless_pass_by_value,
    reason = "callers pass a freshly built JSON value"
)]
pub(crate) fn line(value: serde_json::Value) -> String { value.to_string() }

pub(crate) fn parameterised_response(syntax_accepted: bool, validation_passed: bool) -> String {
    let syntax_answer = if syntax_accepted {
        json!({
            "kind": "accepted",
            "structure": {"kind": "visible"}
        })
    } else {
        json!({"kind": "rejected", "diagnostic": {"line": null, "message": "bad"}})
    };
    let validation_answer = if validation_passed {
        json!({"kind": "passed"})
    } else {
        json!({"kind": "failed", "reason": "absent", "messages": []})
    };
    [
        header(),
        line(json!({"type": "started", "id": "syntax"})),
        line(json!({"type": "answer", "id": "syntax", "answer": syntax_answer})),
        line(json!({"type": "started", "id": "validation"})),
        line(json!({
            "type": "answer",
            "id": "validation",
            "answer": validation_answer
        })),
        line(json!({"type": "done"})),
    ]
    .join("\n")
}

pub(crate) fn complete_response() -> String {
    [
        header(),
        line(json!({"type": "started", "id": "syntax"})),
        line(json!({
            "type": "answer",
            "id": "syntax",
            "answer": {
                "kind": "accepted",
                "structure": {
                    "kind": "visible"
                }
            }
        })),
        line(json!({"type": "started", "id": "validation"})),
        line(json!({
            "type": "answer",
            "id": "validation",
            "answer": {"kind": "failed", "reason": "absent", "messages": []}
        })),
        line(json!({"type": "done"})),
    ]
    .join("\n")
}

pub(crate) fn outcome(response: String) -> ProcessOutcome {
    ProcessOutcome {
        status: ExitKind::Exited(0),
        response: response.into_bytes(),
        stderr_tail: String::new(),
        is_deadline_exceeded: false,
        is_response_truncated: false,
    }
}

#[test]
fn a_complete_response_yields_every_answer() {
    let answers = classify(&outcome(complete_response()), &batch())
        .unwrap_or_else(|error| panic!("a complete response should be well formed: {error}"));
    assert_eq!(answers.iter().count(), 2, "both cases should be answered");
    assert!(
        matches!(
            answers.get(&crate::domain::CaseId::new("syntax")),
            Some(CaseOutcome::Answered(_))
        ),
        "syntax case should carry an answer"
    );
}

#[rstest]
#[case::exit_one(ExitKind::Exited(1))]
#[case::exit_137(ExitKind::Exited(137))]
#[case::signalled(ExitKind::Signalled)]
fn a_non_zero_exit_never_yields_an_answer(#[case] status: ExitKind) {
    let mut process = outcome(complete_response());
    process.status = status;
    match classify(&process, &batch()) {
        Err(BatchFailure::OracleCrash { .. }) => {}
        other => panic!("expected oracle_crash, got {other:?}"),
    }
}

#[test]
fn a_timeout_takes_precedence_over_the_exit_status() {
    let mut process = outcome(complete_response());
    process.is_deadline_exceeded = true;
    assert_eq!(
        classify(&process, &batch()),
        Err(BatchFailure::OracleTimeout),
        "the deadline must dominate a killed child"
    );
}

#[test]
fn a_truncated_response_is_a_protocol_violation_for_every_case() {
    let mut process = outcome(complete_response());
    process.is_response_truncated = true;
    let answers = classify(&process, &batch())
        .unwrap_or_else(|error| panic!("truncation should be a case failure: {error}"));
    for (_, case) in answers.iter() {
        assert!(
            matches!(
                case,
                CaseOutcome::Failed(CaseFailure::ProtocolViolation { .. })
            ),
            "truncation must not become an answer"
        );
    }
}

fn assert_no_answer(response: String) {
    match classify(&outcome(response), &batch()) {
        Ok(answers) => {
            assert_eq!(
                answers.iter().count(),
                2,
                "the malformed response must still be total over the batch"
            );
            for (id, case) in answers.iter() {
                assert!(
                    matches!(
                        case,
                        CaseOutcome::Failed(CaseFailure::ProtocolViolation { .. })
                    ),
                    "case {id} should be a protocol violation, got {case:?}"
                );
            }
        }
        other => panic!("expected protocol violations, got {other:?}"),
    }
}

#[test]
fn a_missing_answer_is_a_protocol_violation() {
    let response = [
        header(),
        line(json!({"type": "started", "id": "syntax"})),
        line(json!({
            "type": "answer",
            "id": "syntax",
            "answer": {"kind": "accepted", "structure": {"kind": "visible"}}
        })),
        line(json!({"type": "done"})),
    ]
    .join("\n");
    let answers = classify(&outcome(response), &batch())
        .unwrap_or_else(|error| panic!("a missing case answer is a case failure: {error}"));
    for id in ["syntax", "validation"] {
        assert!(
            matches!(
                answers.get(&crate::domain::CaseId::new(id)),
                Some(CaseOutcome::Failed(CaseFailure::ProtocolViolation { .. }))
            ),
            "an incomplete response must give case {id} no answer"
        );
    }
}

#[test]
fn a_line_after_done_is_a_protocol_violation() {
    let mut response = complete_response();
    let _ignored = write!(response, "\n{}", line(json!({"type": "done"})));
    assert_no_answer(response);
}

#[test]
fn a_duplicate_answer_is_a_protocol_violation() {
    let mut response = complete_response();
    let _ignored = write!(
        response,
        "\n{}\n{}",
        line(json!({"type": "started", "id": "syntax"})),
        line(json!({"type": "answer", "id": "syntax", "answer": {"kind": "passed"}}))
    );
    assert_no_answer(response);
}

#[test]
fn an_unknown_identifier_is_a_protocol_violation() {
    let mut response = complete_response();
    let _ignored = write!(
        response,
        "\n{}",
        line(json!({"type": "started", "id": "unknown"}))
    );
    assert_no_answer(response);
}

fn single_case_outcome(query_kind: &str, answer: &serde_json::Value) -> CaseOutcome {
    let id = crate::domain::CaseId::new("case");
    let query = match query_kind {
        "syntax" => Query::Syntax(crate::domain::SyntaxQuery {
            mode: crate::domain::SyntaxMode::Line,
            source: "width 240 to 720 px".to_owned(),
        }),
        _ => Query::Validation(crate::domain::ValidationQuery {
            spec: "width 240 to 720 px".to_owned(),
            object: "object".to_owned(),
            observation: crate::domain::Observation::absent(),
        }),
    };
    let batch = required(Batch::new(vec![BatchEntry {
        id: id.clone(),
        query,
    }]));
    let response = [
        header(),
        line(json!({"type": "started", "id": "case"})),
        line(json!({"type": "answer", "id": "case", "answer": answer})),
        line(json!({"type": "done"})),
    ]
    .join("\n");
    let answers = required(classify(&outcome(response), &batch));
    let Some(outcome) = answers.get(&id).cloned() else {
        panic!("the classified response should contain case 'case'");
    };
    outcome
}

#[test]
fn every_syntax_answer_variant_is_reachable() {
    use crate::domain::{OracleAnswer, SyntaxAnswer};
    let accepted = single_case_outcome(
        "syntax",
        &json!({"kind": "accepted", "structure": {"kind": "visible"}}),
    );
    assert!(
        matches!(
            accepted,
            CaseOutcome::Answered(OracleAnswer::Syntax(SyntaxAnswer::Accepted { .. }))
        ),
        "the accepted syntax answer should be reachable, got {accepted:?}"
    );
    let rejected = single_case_outcome(
        "syntax",
        &json!({"kind": "rejected", "diagnostic": {"line": 2, "message": "bad"}}),
    );
    assert!(
        matches!(
            rejected,
            CaseOutcome::Answered(OracleAnswer::Syntax(SyntaxAnswer::Rejected { .. }))
        ),
        "the rejected syntax answer should be reachable, got {rejected:?}"
    );
}

#[test]
fn every_validation_answer_variant_is_reachable() {
    use crate::domain::{FailureReason, OracleAnswer, ValidationAnswer};
    let passed = single_case_outcome("validation", &json!({"kind": "passed"}));
    assert!(
        matches!(
            passed,
            CaseOutcome::Answered(OracleAnswer::Validation(ValidationAnswer::Passed))
        ),
        "the passed validation answer should be reachable, got {passed:?}"
    );
    let failed = single_case_outcome(
        "validation",
        &json!({"kind": "failed", "reason": "out_of_range", "messages": []}),
    );
    assert!(
        matches!(
            failed,
            CaseOutcome::Answered(OracleAnswer::Validation(ValidationAnswer::Failed {
                reason: FailureReason::OutOfRange,
                ..
            }))
        ),
        "the failed validation answer should be reachable, got {failed:?}"
    );
    let rejected = single_case_outcome(
        "validation",
        &json!({"kind": "rejected", "diagnostic": {"line": 2, "message": "bad"}}),
    );
    assert!(
        matches!(
            rejected,
            CaseOutcome::Answered(OracleAnswer::Validation(ValidationAnswer::Rejected { .. }))
        ),
        "the rejected validation answer should be reachable, got {rejected:?}"
    );
}

#[test]
fn every_case_failure_variant_is_reachable() {
    let exception = single_case_outcome(
        "syntax",
        &json!({"kind": "oracle_exception", "detail": "boom"}),
    );
    assert!(
        matches!(
            exception,
            CaseOutcome::Failed(CaseFailure::OracleException { .. })
        ),
        "the oracle_exception failure should be reachable, got {exception:?}"
    );
    let unsupported = single_case_outcome(
        "syntax",
        &json!({"kind": "unsupported_operation", "detail": "viewport"}),
    );
    assert!(
        matches!(
            unsupported,
            CaseOutcome::Failed(CaseFailure::UnsupportedOperation { .. })
        ),
        "the unsupported_operation failure should be reachable, got {unsupported:?}"
    );
    let violation = single_case_outcome(
        "syntax",
        &json!({"kind": "protocol_violation", "detail": "bad line"}),
    );
    assert!(
        matches!(
            violation,
            CaseOutcome::Failed(CaseFailure::ProtocolViolation { .. })
        ),
        "the protocol_violation failure should be reachable, got {violation:?}"
    );
}
