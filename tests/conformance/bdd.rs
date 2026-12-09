//! Behavioural scenarios for the oracle harness.
//!
//! The feature file states the acceptance behaviour in Gherkin. Each step here
//! delegates to the same comparison, corpus, and candidate code the ordinary
//! tests use; the scenarios are a second, readable statement of the same
//! evidence, not a parallel implementation.

use camino::Utf8PathBuf;
use rstest::fixture;
use rstest_bdd_macros::{given, scenario, then, when};
use serde_json::Value;
use tempfile::TempDir;

use crate::{
    acceptance::{
        build_report,
        discrepancy_ids,
        expected_at_upper,
        expected_rejected_syntax,
        load_corpus_at,
    },
    candidate::CandidateMode,
    compare::{Comparison, DiscrepancyKind, inconclusive_batch},
    corpus::{Corpus, CorpusError, default_corpus_root},
    domain::{
        Area,
        Batch,
        BatchEntry,
        BatchFailure,
        CaseId,
        HarnessFailure,
        Observation,
        Oracle,
        Query,
        ValidationQuery,
    },
    java::{JavaInstallation, JavaOracle, PinPolicy},
    manifest::OraclePin,
    record,
    report::Report,
    test_support::{copy_corpus_to, edit_cases, find_case, required_context},
};

/// A corpus copied into a temporary directory.
struct CopiedCorpus {
    root: Utf8PathBuf,
    /// Held so the copy outlives every step that reads it.
    _temp: TempDir,
}

/// State shared by the steps of one scenario.
struct Harness {
    corpus: Option<Corpus>,
    corpus_copy: Option<CopiedCorpus>,
    corpus_error: Option<CorpusError>,
    mode: CandidateMode,
    report: Option<Report>,
    oracle: Option<JavaOracle>,
    batch_failure: Option<BatchFailure>,
    comparison: Option<Comparison>,
}

impl Default for Harness {
    fn default() -> Self {
        Self {
            corpus: None,
            corpus_copy: None,
            corpus_error: None,
            mode: CandidateMode::Reference,
            report: None,
            oracle: None,
            batch_failure: None,
            comparison: None,
        }
    }
}

#[fixture]
fn harness() -> Harness {
    // The second statement keeps rstest's macro expansion from tripping
    // rustc's `unused_braces` lint on a single-expression fixture body.
    let harness = Harness::default();
    Harness { ..harness }
}

fn repository_root() -> Utf8PathBuf { Utf8PathBuf::from(env!("CARGO_MANIFEST_DIR")) }

fn corpus(harness: &Harness) -> &Corpus {
    let Some(corpus) = harness.corpus.as_ref() else {
        panic!("the corpus was not loaded: {:?}", harness.corpus_error);
    };
    corpus
}

fn report(harness: &Harness) -> &Report {
    let Some(report) = harness.report.as_ref() else {
        panic!("no report has been built yet");
    };
    report
}

#[given("the recorded galen-core-v1 seed corpus")]
fn recorded_seed_corpus(harness: &mut Harness) {
    match Corpus::load(&default_corpus_root()) {
        Ok(corpus) => harness.corpus = Some(corpus),
        Err(error) => harness.corpus_error = Some(error),
    }
}

#[given("the reference evaluator")]
fn reference_evaluator(harness: &mut Harness) { harness.mode = CandidateMode::Reference; }

#[given("an evaluator that treats inclusive upper bounds as exclusive")]
fn exclusive_upper_evaluator(harness: &mut Harness) {
    harness.mode = CandidateMode::ExclusiveUpper;
}

#[given("a candidate that accepts every source")]
fn accept_everything_candidate(harness: &mut Harness) {
    harness.mode = CandidateMode::AcceptEverything;
}

#[given("an oracle installation whose Java program does not exist")]
fn missing_oracle_installation(harness: &mut Harness) {
    let installation = JavaInstallation::new(
        repository_root().join("target/no-such-java"),
        record::build_directory(),
    );
    harness.oracle = Some(
        JavaOracle::new(
            installation,
            repository_root(),
            OraclePin::enforced(
                "unused".to_owned(),
                "unused".to_owned(),
                "unused".to_owned(),
            ),
        )
        .with_pin_policy(PinPolicy::Skipped),
    );
}

#[given("a copy of the corpus in which one observation was edited")]
fn corpus_with_edited_observation(harness: &mut Harness) {
    let temp = required_context(TempDir::new(), "cannot create temp dir");
    let target = required_context(
        Utf8PathBuf::try_from(temp.path().join("corpus")),
        "temporary path should be UTF-8",
    );
    required_context(copy_corpus_to(&target), "cannot copy the corpus");
    required_context(
        edit_cases(&target, "dimension-semantics.json", |cases| {
            let case = find_case(cases, "dim-width-range-720");
            let Some(area) = case
                .get_mut("query")
                .and_then(|query| query.get_mut("observation"))
                .and_then(|observation| observation.get_mut("area"))
                .and_then(Value::as_object_mut)
            else {
                panic!("area should be an object");
            };
            area.insert("width".to_owned(), Value::from(721));
        }),
        "cannot edit the corpus copy",
    );
    harness.corpus_copy = Some(CopiedCorpus {
        root: target,
        _temp: temp,
    });
}

#[when("every core validation case is compared with its recorded answer")]
fn compare_all_cases(harness: &mut Harness) {
    let result = required_context(
        build_report(corpus(harness), harness.mode),
        "cannot build the report",
    );
    harness.report = Some(result);
}

#[when("every core syntax case is compared with its recorded answer")]
fn compare_all_syntax_cases(harness: &mut Harness) {
    let result = required_context(
        build_report(corpus(harness), harness.mode),
        "cannot build the report",
    );
    harness.report = Some(result);
}

#[when("the harness asks the oracle about \"{spec}\"")]
fn ask_oracle(harness: &mut Harness, spec: String) {
    let query = Query::Validation(ValidationQuery {
        spec,
        object: "object".to_owned(),
        observation: Observation::displayed(Area {
            left: 0,
            top: 0,
            width: 720,
            height: 100,
        }),
    });
    let id = CaseId::new("asked");
    let batch = required_context(
        Batch::new(vec![BatchEntry {
            id: id.clone(),
            query: query.clone(),
        }]),
        "the single-query batch should be valid",
    );
    let Some(oracle) = harness.oracle.as_ref() else {
        panic!("no oracle installation has been configured");
    };
    match oracle.answer(&batch) {
        Ok(_answers) => harness.comparison = None,
        Err(failure) => {
            harness.comparison = Some(inconclusive_batch(&failure));
            harness.batch_failure = Some(failure);
        }
    }
}

#[when("the corpus is loaded")]
fn load_copied_corpus(harness: &mut Harness) {
    let root = harness.corpus_copy.as_ref().map_or_else(
        || panic!("no corpus copy has been prepared"),
        |copy| copy.root.clone(),
    );
    match load_corpus_at(&root) {
        Ok(corpus) => harness.corpus = Some(corpus),
        Err(error) => harness.corpus_error = Some(error),
    }
}

#[then("no discrepancy is reported")]
fn no_discrepancy(harness: &Harness) {
    let report = report(harness);
    assert!(
        report.discrepancies.is_empty(),
        "expected no discrepancy, found {:?}",
        report.discrepancies
    );
    assert!(
        report.is_passing(),
        "the run should pass:\n{}",
        report.render()
    );
}

#[then("every required partition has at least one eligible case")]
fn every_partition_is_present(harness: &Harness) {
    let report = report(harness);
    assert!(
        report.missing_partitions.is_empty(),
        "missing partitions: {:?}",
        report.missing_partitions
    );
}

#[then("a semantic discrepancy is reported for exactly the at-upper witnesses")]
fn semantic_discrepancies_are_at_upper(harness: &Harness) {
    let observed = discrepancy_ids(report(harness), DiscrepancyKind::Semantic);
    let expected = expected_at_upper(corpus(harness));
    assert!(!expected.is_empty(), "the at-upper set must not be empty");
    assert_eq!(
        observed, expected,
        "the exclusive-upper mutant should disagree exactly at inclusive upper bounds"
    );
}

#[then("one of them is \"{case_id}\"")]
fn one_discrepancy_is(harness: &Harness, case_id: String) {
    let observed = discrepancy_ids(report(harness), DiscrepancyKind::Semantic);
    assert!(
        observed.contains(&CaseId::new(case_id.clone())),
        "{case_id} should be among the semantic discrepancies: {observed:?}"
    );
}

#[then("a rejection discrepancy is reported for exactly the rejected cases")]
fn rejection_discrepancies_are_exact(harness: &Harness) {
    let observed = discrepancy_ids(report(harness), DiscrepancyKind::Rejection);
    let expected = expected_rejected_syntax(corpus(harness));
    assert!(!expected.is_empty(), "the rejected set must not be empty");
    assert_eq!(
        observed, expected,
        "accepting everything should disagree exactly on rejected syntax"
    );
}

#[then("the outcome is the harness failure \"{failure}\"")]
fn outcome_is_failure(harness: &Harness, failure: String) {
    match (failure.as_str(), harness.batch_failure.as_ref()) {
        ("oracle_unavailable", Some(BatchFailure::OracleUnavailable(_))) => {}
        (name, found) => panic!("expected harness failure {name}, got {found:?}"),
    }
}

#[then("the comparison is inconclusive")]
fn comparison_is_inconclusive(harness: &Harness) {
    let Some(comparison) = harness.comparison.as_ref() else {
        panic!("no comparison has been made");
    };
    assert!(
        comparison.is_inconclusive(),
        "a missing runtime must compare as inconclusive, got {comparison:?}"
    );
    assert!(
        matches!(
            comparison.inconclusive_failure(),
            Some(HarnessFailure::Batch(BatchFailure::OracleUnavailable(_)))
        ),
        "the comparison should carry the oracle_unavailable failure"
    );
}

#[then("loading fails with a broken-seal error naming that case file")]
fn loading_fails_with_broken_seal(harness: &Harness) {
    match harness.corpus_error.as_ref() {
        Some(CorpusError::BrokenSeal { path, .. }) => {
            assert_eq!(
                path, "cases/dimension-semantics.json",
                "the broken seal should name the edited case file"
            );
        }
        other => panic!("expected a broken-seal error, got {other:?}"),
    }
}

#[scenario(
    path = "tests/features/oracle_harness.feature",
    name = "The reference evaluator agrees with the recorded oracle answers"
)]
fn reference_evaluator_agrees(harness: Harness) { let _ = harness; }

#[scenario(
    path = "tests/features/oracle_harness.feature",
    name = "An exclusive upper bound is exposed at the boundary witnesses"
)]
fn exclusive_upper_is_exposed(harness: Harness) { let _ = harness; }

#[scenario(
    path = "tests/features/oracle_harness.feature",
    name = "A candidate that accepts everything is exposed"
)]
fn accept_everything_is_exposed(harness: Harness) { let _ = harness; }

#[scenario(
    path = "tests/features/oracle_harness.feature",
    name = "A missing oracle runtime is inconclusive, not a rejection"
)]
fn missing_runtime_is_inconclusive(harness: Harness) { let _ = harness; }

#[scenario(
    path = "tests/features/oracle_harness.feature",
    name = "A corpus changed after recording fails the run"
)]
fn changed_corpus_fails(harness: Harness) { let _ = harness; }
