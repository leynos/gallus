//! Property and completeness tests for the process-outcome classifier.
//!
//! The properties cover well-formed responses built by construction, single
//! structured mutations, and arbitrary bytes. The completeness test names
//! every answer and every case or batch failure the classifier can produce.

use proptest::prelude::*;
use serde_json::json;

use crate::{
    classify::{ExitKind, classify},
    classify_tests::{batch, complete_response, header, line, outcome, parameterised_response},
    domain::{BatchAnswers, BatchFailure, CaseFailure, CaseOutcome},
};

proptest! {
    #[test]
    fn well_formed_responses_are_single_valued(
        syntax_accepted in any::<bool>(),
        validation_passed in any::<bool>(),
    ) {
        let response = parameterised_response(syntax_accepted, validation_passed);
        let result = classify(&outcome(response), &batch());
        prop_assert!(result.is_ok(), "a well-formed response should be accepted");
        let answers = result.unwrap_or_else(|_| {
            BatchAnswers::fail_all(
                &batch(),
                &CaseFailure::ProtocolViolation {
                    detail: "unreachable fallback".to_owned(),
                },
            )
        });
        prop_assert_eq!(answers.iter().count(), 2, "both cases should be answered");
        let syntax = answers.get(&crate::domain::CaseId::new("syntax"));
        if syntax_accepted {
            prop_assert!(matches!(
                syntax,
                Some(CaseOutcome::Answered(crate::domain::OracleAnswer::Syntax(
                    crate::domain::SyntaxAnswer::Accepted { .. }
                )))
            ), "the syntax case should be accepted");
        } else {
            prop_assert!(matches!(
                syntax,
                Some(CaseOutcome::Answered(crate::domain::OracleAnswer::Syntax(
                    crate::domain::SyntaxAnswer::Rejected { .. }
                )))
            ), "the syntax case should be rejected");
        }
        let validation = answers.get(&crate::domain::CaseId::new("validation"));
        if validation_passed {
            prop_assert!(matches!(
                validation,
                Some(CaseOutcome::Answered(crate::domain::OracleAnswer::Validation(
                    crate::domain::ValidationAnswer::Passed
                )))
            ), "the validation case should pass");
        } else {
            prop_assert!(matches!(
                validation,
                Some(CaseOutcome::Answered(crate::domain::OracleAnswer::Validation(
                    crate::domain::ValidationAnswer::Failed { .. }
                )))
            ), "the validation case should fail");
        }
    }

    #[test]
    fn structured_mutations_never_invent_answers(mutation in 0_u8..3) {
        let reference_result = classify(&outcome(complete_response()), &batch());
        prop_assert!(
            reference_result.is_ok(),
            "the reference response should be well formed"
        );
        let reference = reference_result.unwrap_or_else(|_| {
            BatchAnswers::fail_all(
                &batch(),
                &CaseFailure::ProtocolViolation {
                    detail: "unreachable fallback".to_owned(),
                },
            )
        });
        let mutated = match mutation {
            0 => [
                header(),
                line(json!({"type": "started", "id": "syntax"})),
                line(json!({
                    "type": "answer",
                    "id": "syntax",
                    "answer": {"kind": "accepted", "structure": {"kind": "visible"}}
                })),
                line(json!({"type": "started", "id": "validation"})),
                line(json!({"type": "done"})),
            ]
            .join("\n"),
            1 => [
                header(),
                line(json!({"type": "started", "id": "syntax"})),
                line(json!({
                    "type": "answer",
                    "id": "syntax",
                    "answer": {"kind": "accepted", "structure": {"kind": "visible"}}
                })),
                line(json!({"type": "started", "id": "syntax"})),
                line(json!({
                    "type": "answer",
                    "id": "syntax",
                    "answer": {"kind": "rejected", "diagnostic": {"line": null, "message": "x"}}
                })),
                line(json!({"type": "started", "id": "validation"})),
                line(json!({
                    "type": "answer",
                    "id": "validation",
                    "answer": {"kind": "failed", "reason": "absent", "messages": []}
                })),
                line(json!({"type": "done"})),
            ]
            .join("\n"),
            _ => [
                header(),
                line(json!({"type": "started", "id": "syntax"})),
                line(json!({
                    "type": "answer",
                    "id": "syntax",
                    "answer": {"kind": "accepted", "structure": {"kind": "visible"}}
                })),
                line(json!({"type": "started", "id": "validation"})),
                line(json!({
                    "type": "answer",
                    "id": "validation",
                    "answer": {"kind": "failed", "reason": "absent", "messages": []}
                })),
                line(json!({"type": "started", "id": "unknown"})),
                line(json!({"type": "done"})),
            ]
            .join("\n"),
        };
        if let Ok(answers) = classify(&outcome(mutated), &batch()) {
            for (id, case) in answers.iter() {
                if matches!(case, CaseOutcome::Answered(_)) {
                    prop_assert_eq!(Some(case), reference.get(id), "a mutation must not invent an answer");
                }
            }
        }
    }

    #[test]
    fn arbitrary_bytes_never_panic(bytes in proptest::collection::vec(any::<u8>(), 0..4096)) {
        let mut process = outcome(String::new());
        process.response = bytes;
        if let Ok(answers) = classify(&process, &batch()) {
            prop_assert_eq!(answers.iter().count(), 2, "arbitrary bytes must stay total");
        }
    }
}

#[test]
fn every_classifier_variant_is_reachable() {
    let syntax_accepted = json!({
        "kind": "accepted",
        "structure": {"kind": "visible"}
    });
    let syntax_rejected =
        json!({"kind": "rejected", "diagnostic": {"line": null, "message": "bad"}});
    let passed = json!({"kind": "passed"});
    let failed = json!({"kind": "failed", "reason": "absent", "messages": []});
    let validation_rejected =
        json!({"kind": "rejected", "diagnostic": {"line": null, "message": "bad"}});
    for (value, kind) in [
        (syntax_accepted, crate::domain::AnswerKind::Syntax),
        (syntax_rejected, crate::domain::AnswerKind::Syntax),
        (passed, crate::domain::AnswerKind::Validation),
        (failed, crate::domain::AnswerKind::Validation),
        (validation_rejected, crate::domain::AnswerKind::Validation),
    ] {
        assert!(
            crate::domain::parse_answer(&value, kind).is_ok(),
            "every answer kind should parse"
        );
    }
    for failure in [
        json!({"kind": "oracle_exception", "detail": "boom"}),
        json!({"kind": "unsupported_operation", "detail": "unsupported"}),
        json!({"kind": "protocol_violation", "detail": "malformed"}),
    ] {
        assert!(
            crate::domain::parse_answer(&failure, crate::domain::AnswerKind::Syntax).is_ok(),
            "every case-failure kind should parse"
        );
    }
    let mut deadline = outcome(String::new());
    deadline.is_deadline_exceeded = true;
    assert!(
        matches!(
            classify(&deadline, &batch()),
            Err(BatchFailure::OracleTimeout)
        ),
        "the deadline must produce oracle_timeout"
    );
    let mut crashed = outcome(String::new());
    crashed.status = ExitKind::Exited(1);
    assert!(
        matches!(
            classify(&crashed, &batch()),
            Err(BatchFailure::OracleCrash { .. })
        ),
        "a non-zero exit must produce oracle_crash"
    );
}
