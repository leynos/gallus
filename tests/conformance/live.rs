//! Live verification against the pinned Galen build.
//!
//! These tests are ignored in ordinary runs and selected by `make
//! oracle-verify`. They require a built oracle (`make oracle-build`), a JDK of
//! feature release 21, and Maven on first use for the build. A missing runtime
//! fails verification instead of skipping it: no answer from the oracle is an
//! inconclusive harness outcome, never a pass.

use std::{error::Error, time::Duration};

use camino::Utf8PathBuf;

use crate::{
    corpus::{Corpus, default_corpus_root},
    domain::{
        Area,
        Batch,
        BatchAnswers,
        BatchEntry,
        BatchFailure,
        CaseFailure,
        CaseId,
        CaseOutcome,
        Observation,
        Oracle,
        Query,
        ValidationQuery,
    },
    java::{JavaInstallation, JavaOracle},
    record,
    test_support::{required, required_option},
};

fn repository_root() -> Utf8PathBuf { Utf8PathBuf::from(env!("CARGO_MANIFEST_DIR")) }

fn live_oracle(corpus: &Corpus) -> Result<JavaOracle, BatchFailure> {
    JavaOracle::from_build_dir(
        &repository_root(),
        &record::build_directory(),
        corpus.manifest.oracle.clone(),
    )
}

fn load_resources() -> Result<(Corpus, Batch), Box<dyn Error>> {
    let corpus = Corpus::load(&default_corpus_root())?;
    let batch = corpus.batch()?;
    Ok((corpus, batch))
}

/// Every case's live answer equals its recorded answer.
#[test]
#[ignore = "asks the live pinned oracle; run via make oracle-verify"]
fn verify_recorded() {
    let (corpus, batch) = required(load_resources());
    let answers = required(required(live_oracle(&corpus)).answer(&batch));
    assert_eq!(
        answers.iter().count(),
        corpus.cases.len(),
        "the live oracle should answer every case exactly once"
    );
    for case in &corpus.cases {
        let live = answers.get(&case.id);
        let recorded = corpus.answer(&case.id);
        assert_eq!(
            live, recorded,
            "live answer for case {} differs from the recorded answer",
            case.id
        );
    }
}

/// Answering in reverse order produces the same answers.
#[test]
#[ignore = "asks the live pinned oracle; run via make oracle-verify"]
fn reverse_order_matches() {
    let (corpus, batch) = required(load_resources());
    let mut entries = batch.entries().to_vec();
    entries.reverse();
    let reversed = required(Batch::new(entries));
    let answers = required(required(live_oracle(&corpus)).answer(&reversed));
    for case in &corpus.cases {
        assert_eq!(
            answers.get(&case.id),
            corpus.answer(&case.id),
            "reverse-order answer for case {} differs from the recorded answer",
            case.id
        );
    }
}

/// A special-object lookup without an independent observation is unsupported.
#[test]
#[ignore = "asks the live pinned oracle; run via make oracle-verify"]
fn special_object_lookup_is_unsupported() {
    let (corpus, _batch) = required(load_resources());
    let query = Query::Validation(ValidationQuery {
        spec: "inside viewport".to_owned(),
        object: "object".to_owned(),
        observation: Observation::displayed(Area {
            left: 0,
            top: 0,
            width: 720,
            height: 100,
        }),
    });
    let id = CaseId::new("special-object");
    let batch = required(Batch::new(vec![BatchEntry {
        id: id.clone(),
        query,
    }]));
    let answers = required(required(live_oracle(&corpus)).answer(&batch));
    let outcome = required_option(answers.get(&id), "the special-object answer");
    assert!(
        matches!(
            outcome,
            CaseOutcome::Failed(CaseFailure::UnsupportedOperation { .. })
        ),
        "a special-object lookup must be unsupported, got {outcome:?}"
    );
}

/// A one-millisecond parent deadline is reported as `oracle_timeout`.
#[test]
#[ignore = "asks the live pinned oracle; run via make oracle-verify"]
fn timeout_is_reported() {
    let (corpus, batch) = required(load_resources());
    let oracle = required(live_oracle(&corpus)).with_deadline(Duration::from_millis(1));
    let result = oracle.answer(&batch);
    assert_eq!(
        result,
        Err(BatchFailure::OracleTimeout),
        "a one-millisecond deadline must be oracle_timeout"
    );
}

/// An in-memory manifest mutation is reported as `pin_mismatch`.
#[test]
#[ignore = "asks the live pinned oracle; run via make oracle-verify"]
fn manifest_mismatch_is_reported() {
    let (corpus, batch) = required(load_resources());
    let mut expectation = corpus.manifest.oracle.clone();
    expectation
        .properties
        .insert("galen.range.approximation".to_owned(), "5".to_owned());
    let installation = required(JavaInstallation::from_build_dir(&record::build_directory()));
    let oracle = JavaOracle::new(installation, repository_root(), expectation);
    let result = oracle.answer(&batch);
    assert!(
        matches!(result, Err(BatchFailure::PinMismatch(_))),
        "an altered manifest must be pin_mismatch, got {result:?}"
    );
}

/// A missing Java program is reported as `oracle_unavailable`.
#[test]
#[ignore = "asks the live pinned oracle; run via make oracle-verify"]
fn missing_java_is_unavailable() {
    let (corpus, batch) = required(load_resources());
    let installation = JavaInstallation::new(
        repository_root().join("target/no-such-java"),
        record::build_directory(),
    );
    let oracle = JavaOracle::new(
        installation,
        repository_root(),
        corpus.manifest.oracle.clone(),
    );
    let result = oracle.answer(&batch);
    assert!(
        matches!(result, Err(BatchFailure::OracleUnavailable(_))),
        "a missing Java program must be oracle_unavailable, got {result:?}"
    );
}

/// The live oracle must not leave two answers for one identifier.
#[test]
#[ignore = "asks the live pinned oracle; run via make oracle-verify"]
fn answers_are_single_valued() {
    let (corpus, batch) = required(load_resources());
    let answers: BatchAnswers = required(required(live_oracle(&corpus)).answer(&batch));
    assert_eq!(
        answers.iter().count(),
        batch.entries().len(),
        "the live oracle should answer every requested case exactly once"
    );
    let requested: std::collections::BTreeSet<&CaseId> =
        batch.entries().iter().map(|entry| &entry.id).collect();
    let answered: std::collections::BTreeSet<&CaseId> = answers.iter().map(|(id, _)| id).collect();
    assert_eq!(
        answered, requested,
        "the live answer set should match the requested identifiers"
    );
}
