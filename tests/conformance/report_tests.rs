//! Unit tests for the rendered conformance report.
//!
//! These tests pin the denominators, the fail-closed partition checks, and the
//! stable text rendering.

use std::collections::BTreeSet;

use rstest::rstest;

use crate::{
    compare::{Comparison, DiscrepancyKind},
    domain::{AnswerKind, CaseId, Disposition},
    report::{Exclusion, KindCount, Partition, Report, ReportEntry},
};

struct EntrySpec<'a> {
    id: &'a str,
    partitions: &'a [Partition],
    comparison: Option<Comparison>,
    oracle_accepted: bool,
    candidate_accepted: bool,
    answer_kind: AnswerKind,
}

fn entry(spec: EntrySpec<'_>) -> ReportEntry {
    ReportEntry {
        id: CaseId::new(spec.id),
        disposition: Disposition::Core,
        exclusion: Exclusion::Included,
        partitions: spec.partitions.iter().copied().collect::<BTreeSet<_>>(),
        comparison: spec.comparison,
        oracle_accepted: spec.oracle_accepted,
        candidate_accepted: spec.candidate_accepted,
        answer_kind: spec.answer_kind,
    }
}

fn agreeing(id: &str, partitions: &[Partition], answer_kind: AnswerKind) -> ReportEntry {
    entry(EntrySpec {
        id,
        partitions,
        comparison: Some(Comparison::Agree),
        oracle_accepted: true,
        candidate_accepted: true,
        answer_kind,
    })
}

fn passing_entries() -> Vec<ReportEntry> {
    vec![
        agreeing(
            "accepted",
            &[Partition::AcceptedSyntax, Partition::Structure],
            AnswerKind::Syntax,
        ),
        entry(EntrySpec {
            id: "rejected",
            partitions: &[Partition::RejectedSyntax],
            comparison: Some(Comparison::Agree),
            oracle_accepted: false,
            candidate_accepted: false,
            answer_kind: AnswerKind::Syntax,
        }),
        agreeing(
            "semantics-pass",
            &[Partition::PassingSemantics],
            AnswerKind::Validation,
        ),
        agreeing(
            "semantics-fail",
            &[Partition::FailingSemantics],
            AnswerKind::Validation,
        ),
        agreeing(
            "visible",
            &[Partition::PassingSemantics, Partition::Visible],
            AnswerKind::Validation,
        ),
    ]
}

#[test]
fn a_fully_agreeing_run_passes() {
    let report = Report::from_entries(&passing_entries());
    assert!(report.is_passing(), "a complete agreeing run should pass");
    assert_eq!(
        report.recognition,
        KindCount {
            eligible: 5,
            disagreements: 0
        },
        "all five cases are comparable"
    );
}

#[test]
fn an_exclusive_upper_mutant_fails_the_semantic_denominator() {
    let mut entries = passing_entries();
    let Some(entry) = entries.get_mut(2) else {
        panic!("the fixture should contain the semantic case");
    };
    entry.comparison = Some(Comparison::Discrepancy(DiscrepancyKind::Semantic));
    let report = Report::from_entries(&entries);
    assert!(!report.is_passing(), "a semantic discrepancy must fail");
    assert_eq!(
        report.semantic.disagreements, 1,
        "one semantic disagreement should be counted"
    );
    assert_eq!(
        report.discrepancies,
        vec![(CaseId::new("semantics-pass"), DiscrepancyKind::Semantic)],
        "the discrepant case should be named"
    );
}

#[rstest]
#[case::accepted_syntax(Partition::AcceptedSyntax)]
#[case::rejected_syntax(Partition::RejectedSyntax)]
#[case::structure(Partition::Structure)]
#[case::passing_semantics(Partition::PassingSemantics)]
#[case::failing_semantics(Partition::FailingSemantics)]
#[case::visible(Partition::Visible)]
fn an_empty_partition_fails_the_run(#[case] partition: Partition) {
    let entries: Vec<ReportEntry> = passing_entries()
        .into_iter()
        .filter(|entry| !entry.partitions.contains(&partition))
        .collect();
    let report = Report::from_entries(&entries);
    assert!(
        !report.is_passing(),
        "an empty {partition:?} partition must fail the run"
    );
    assert!(
        report.missing_partitions.contains(&partition),
        "the empty {partition:?} partition should be named"
    );
}

#[test]
fn every_inconclusive_case_fails_with_zero_agreements() {
    let entries: Vec<ReportEntry> = passing_entries()
        .into_iter()
        .map(|mut entry| {
            entry.comparison = Some(Comparison::Inconclusive(
                crate::domain::HarnessFailure::Batch(crate::domain::BatchFailure::OracleTimeout),
            ));
            entry
        })
        .collect();
    let report = Report::from_entries(&entries);
    assert!(!report.is_passing(), "inconclusive cases must fail the run");
    assert_eq!(report.comparable, 0, "no case should be comparable");
    assert_eq!(
        report.inconclusive, 5,
        "every case should be counted as inconclusive"
    );
    assert_eq!(
        report.recognition.eligible, 0,
        "agreement counts must be empty, not vacuous"
    );
}

#[test]
fn quirks_are_reported_but_not_counted() {
    let mut entries = passing_entries();
    entries.push(ReportEntry {
        id: CaseId::new("quirk"),
        disposition: Disposition::Quirk,
        exclusion: Exclusion::Included,
        partitions: BTreeSet::new(),
        comparison: None,
        oracle_accepted: true,
        candidate_accepted: true,
        answer_kind: AnswerKind::Syntax,
    });
    let report = Report::from_entries(&entries);
    assert!(report.is_passing(), "a quirk must not fail the run");
    assert_eq!(report.quirk, 1, "the quirk should be reported separately");
    assert_eq!(
        report.recognition.eligible, 5,
        "the quirk must not enter the denominator"
    );
}

#[test]
fn report_rendering_is_stable() {
    let report = Report::from_entries(&passing_entries());
    insta::assert_snapshot!("report", report.render());
}
