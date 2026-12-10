//! Integrity tests over small tampered copies of the committed corpus.
//!
//! Each test breaks exactly one integrity rule, re-seals the copy where the
//! rule is not the seal itself, and expects the loader to name that rule. The
//! seal is a second, independent barrier: a hand edit without re-sealing must
//! fail even before the semantic checks run.

use camino::Utf8PathBuf;
use rstest::{fixture, rstest};
use serde_json::Value;
use tempfile::TempDir;

use crate::{
    corpus::{Corpus, CorpusError},
    test_support::{
        case_id,
        copy_corpus_to,
        edit_cases,
        edit_expected,
        find_case,
        read_json,
        required,
        reseal,
        write_json,
    },
};

fn object_mut(value: &mut Value) -> &mut serde_json::Map<String, Value> {
    let Some(object) = value.as_object_mut() else {
        panic!("expected a JSON object");
    };
    object
}

fn observation_mut(case: &mut Value) -> &mut serde_json::Map<String, Value> {
    let Some(observation) = case
        .get_mut("query")
        .and_then(|query| query.get_mut("observation"))
    else {
        panic!("the case should have an observation");
    };
    object_mut(observation)
}

fn observation_area_mut(case: &mut Value) -> &mut serde_json::Map<String, Value> {
    let Some(area) = case
        .get_mut("query")
        .and_then(|query| query.get_mut("observation"))
        .and_then(|observation| observation.get_mut("area"))
    else {
        panic!("observation should have an area");
    };
    object_mut(area)
}

fn origin_mut(case: &mut Value) -> &mut serde_json::Map<String, Value> {
    let Some(origin) = case.get_mut("origin") else {
        panic!("case should have an origin");
    };
    object_mut(origin)
}

fn first_record(records: &[Value]) -> Value {
    let Some(record) = records.first().cloned() else {
        panic!("expected a non-empty array");
    };
    record
}

#[fixture]
fn copy_corpus() -> (TempDir, Utf8PathBuf) {
    let temp = required(TempDir::new());
    let target = required(Utf8PathBuf::try_from(temp.path().join("corpus")));
    required(copy_corpus_to(&target));
    (temp, target)
}

fn expect_error(root: &camino::Utf8Path) -> CorpusError {
    match Corpus::load(root) {
        Ok(_) => panic!("the tampered corpus should not load"),
        Err(error) => error,
    }
}

/// Which corpus file a seal test edits.
#[derive(Debug, Clone, Copy)]
enum SealEdit {
    CaseFile,
    ExpectedFile,
}

#[rstest]
#[case::case_file(SealEdit::CaseFile, "cases/dimension-syntax.json")]
#[case::expected_file(SealEdit::ExpectedFile, "expected/dimension-syntax.json")]
fn an_edit_without_resealing_breaks_the_seal(
    copy_corpus: (TempDir, Utf8PathBuf),
    #[case] edit: SealEdit,
    #[case] expected_path: &str,
) {
    let (_temp, root) = copy_corpus;
    match edit {
        SealEdit::CaseFile => required(edit_cases(&root, "dimension-syntax.json", |cases| {
            let case = find_case(cases, "dim-width-between");
            object_mut(case).insert(
                "tags".to_owned(),
                Value::Array(vec![Value::String("edited".to_owned())]),
            );
        })),
        SealEdit::ExpectedFile => {
            required(edit_expected(&root, "dimension-syntax.json", |records| {
                records.pop();
            }));
        }
    }
    match expect_error(&root) {
        CorpusError::BrokenSeal { path, .. } => {
            assert_eq!(
                path, expected_path,
                "the broken seal should name the edited file"
            );
        }
        other => panic!("expected broken seal, got {other:?}"),
    }
}

#[rstest]
fn an_observation_changed_after_recording_breaks_the_query_digest(
    copy_corpus: (TempDir, Utf8PathBuf),
) {
    let (_temp, root) = copy_corpus;
    required(edit_cases(&root, "dimension-semantics.json", |cases| {
        let case = find_case(cases, "dim-width-range-720");
        observation_area_mut(case).insert("width".to_owned(), Value::from(721));
    }));
    required(reseal(&root));
    match expect_error(&root) {
        CorpusError::QueryDigestMismatch(id) => {
            assert_eq!(
                id.as_str(),
                "dim-width-range-720",
                "the mismatched record should name the changed case"
            );
        }
        other => panic!("expected a query digest mismatch, got {other:?}"),
    }
}

#[rstest]
fn an_unknown_profile_is_rejected(copy_corpus: (TempDir, Utf8PathBuf)) {
    let (_temp, root) = copy_corpus;
    let manifest_path = root.join("manifest.json");
    let mut manifest = required(read_json(&manifest_path));
    object_mut(&mut manifest).insert(
        "profile".to_owned(),
        Value::String("other-profile".to_owned()),
    );
    required(write_json(&manifest_path, &manifest));
    required(reseal(&root));
    assert!(
        matches!(expect_error(&root), CorpusError::ProfileMismatch { .. }),
        "a corpus declared for another profile should be rejected"
    );
}

/// One case-level integrity rule broken by a test.
#[derive(Debug, Clone, Copy)]
enum Tamper {
    DuplicateIdentifier,
    MissingLicence,
    EmptyOrigin,
    MissingPrediction,
    InconsistentObservation,
}

#[rstest]
#[case::duplicate_identifier(Tamper::DuplicateIdentifier)]
#[case::missing_licence(Tamper::MissingLicence)]
#[case::empty_origin(Tamper::EmptyOrigin)]
#[case::missing_prediction(Tamper::MissingPrediction)]
#[case::inconsistent_observation(Tamper::InconsistentObservation)]
fn a_case_rule_violation_is_rejected(copy_corpus: (TempDir, Utf8PathBuf), #[case] tamper: Tamper) {
    let (_temp, root) = copy_corpus;
    let file = match tamper {
        Tamper::InconsistentObservation => "visible.json",
        _ => "dimension-syntax.json",
    };
    required(edit_cases(&root, file, |cases| {
        apply_tamper(cases, tamper);
    }));
    required(reseal(&root));
    let error = expect_error(&root);
    assert_case_rule_error(tamper, &error);
}

fn apply_tamper(cases: &mut Vec<Value>, tamper: Tamper) {
    match tamper {
        Tamper::DuplicateIdentifier => {
            let duplicate = find_case(cases, "dim-width-between").clone();
            cases.push(duplicate);
        }
        Tamper::MissingLicence => {
            let case = find_case(cases, "dim-width-between");
            object_mut(case).insert("licence".to_owned(), Value::String(String::new()));
        }
        Tamper::EmptyOrigin => {
            let case = find_case(cases, "dim-upstream-width-exact");
            origin_mut(case).insert("changes".to_owned(), Value::String(String::new()));
        }
        Tamper::MissingPrediction => {
            let case = find_case(cases, "dim-width-between");
            object_mut(case).remove("prediction");
        }
        Tamper::InconsistentObservation => {
            let case = find_case(cases, "visible-present");
            observation_mut(case).insert("present".to_owned(), Value::Bool(false));
        }
    }
}

fn assert_case_rule_error(tamper: Tamper, error: &CorpusError) {
    let matched = matches!(
        (tamper, error),
        (Tamper::DuplicateIdentifier, CorpusError::DuplicateCase(_))
            | (Tamper::MissingLicence, CorpusError::MissingLicence(_))
            | (Tamper::EmptyOrigin, CorpusError::MissingOrigin(_))
            | (Tamper::MissingPrediction, CorpusError::MissingPrediction(_))
            | (
                Tamper::InconsistentObservation,
                CorpusError::InvalidObservation(_)
            )
    );
    assert!(matched, "unexpected error for {tamper:?}: {error:?}");
}

#[rstest]
fn a_missing_expected_record_is_rejected(copy_corpus: (TempDir, Utf8PathBuf)) {
    let (_temp, root) = copy_corpus;
    required(edit_expected(&root, "dimension-syntax.json", |records| {
        records.retain(|record| case_id(record) != "dim-width-between");
    }));
    required(reseal(&root));
    assert!(
        matches!(expect_error(&root), CorpusError::MissingExpected(_)),
        "a missing expected record should be named"
    );
}

#[rstest]
fn an_orphan_expected_record_is_rejected(copy_corpus: (TempDir, Utf8PathBuf)) {
    let (_temp, root) = copy_corpus;
    required(edit_expected(&root, "dimension-syntax.json", |records| {
        let mut orphan = first_record(records);
        object_mut(&mut orphan).insert("id".to_owned(), Value::String("orphan-case".to_owned()));
        records.push(orphan);
    }));
    required(reseal(&root));
    assert!(
        matches!(expect_error(&root), CorpusError::OrphanExpected(_)),
        "an orphan expected record should be named"
    );
}
