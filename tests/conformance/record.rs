//! Recording oracle answers into the corpus.
//!
//! This module owns the only code that writes expected files and the seal.
//! Expected files are never hand-edited: the recorder asks the pinned build,
//! writes the answers it obtained, and seals every case file and expected file
//! into the manifest. Recording is an ignored test so a normal `make test`
//! never writes; `make oracle-record` selects it by name.

use std::{collections::BTreeMap, error::Error};

use camino::{Utf8Path, Utf8PathBuf};
use cap_std::{ambient_authority, fs::Dir};

use crate::{
    corpus::{CaseSet, ExpectedRecord, default_corpus_root},
    domain::{Batch, BatchEntry, BatchFailure, CaseId, CaseOutcome},
    java::JavaOracle,
    manifest::{CORPUS_FORMAT, Manifest, OraclePin, PROFILE, RuntimeInfo, sha256_hex},
    pin,
    wire::outcome_value,
};

/// Records every case's answer from the pinned Galen build.
#[test]
#[ignore = "writes oracle answers and the corpus seal; run via make oracle-record"]
fn write_expected() -> Result<(), Box<dyn Error>> { record_all() }

fn repository_root() -> Utf8PathBuf { Utf8PathBuf::from(env!("CARGO_MANIFEST_DIR")) }

fn record_all() -> Result<(), Box<dyn Error>> {
    let repository = repository_root();
    let corpus_root = default_corpus_root();
    let case_set = CaseSet::load(&corpus_root)?;
    let build_dir = repository.join("target/galen-oracle");
    let digests = pin::compute(&repository, &build_dir)?;
    let expectation = OraclePin::enforced(digests.classpath, digests.adapter, digests.checksums);
    let oracle = JavaOracle::from_build_dir(&repository, &build_dir, expectation.clone())?;
    let batch = batch_for(&case_set.cases)?;
    let (answers, recorded_header) = oracle.answer_with_header(&batch)?;
    let header = recorded_header.ok_or_else(|| {
        std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "the adapter response had no valid header, so no runtime can be recorded",
        )
    })?;
    record_answers(
        &corpus_root,
        &case_set,
        &answers,
        RecordedIdentity {
            header: &header,
            expectation,
        },
    )
}

/// The enforced identity and recorded runtime header for one recording.
struct RecordedIdentity<'a> {
    header: &'a crate::classify::Header,
    expectation: OraclePin,
}

/// Writes expected files and the manifest for an already-obtained batch.
fn record_answers(
    corpus_root: &Utf8Path,
    case_set: &CaseSet,
    answers: &crate::domain::BatchAnswers,
    identity: RecordedIdentity<'_>,
) -> Result<(), Box<dyn Error>> {
    ensure_recordable(case_set, answers)?;
    let dir = Dir::open_ambient_dir(corpus_root.as_std_path(), ambient_authority())?;
    dir.create_dir_all("expected")?;
    remove_stale_expected(&dir, case_set)?;
    write_expected_files(&dir, case_set, answers)?;
    let seal = seal_corpus(&dir, case_set)?;
    let manifest = Manifest {
        format: CORPUS_FORMAT.to_owned(),
        profile: PROFILE.to_owned(),
        oracle: identity.expectation,
        runtime: RuntimeInfo::from_header(identity.header),
        seal,
    };
    dir.write(
        "manifest.json",
        format!("{}\n", serde_json::to_string_pretty(&manifest)?),
    )?;
    Ok(())
}

/// Refuses to record a case failure that is not explicitly quarantined.
fn ensure_recordable(
    case_set: &CaseSet,
    answers: &crate::domain::BatchAnswers,
) -> Result<(), Box<dyn Error>> {
    for case in &case_set.cases {
        let outcome = answers
            .get(&case.id)
            .ok_or_else(|| missing_answer(&case.id))?;
        let is_blocked = match (case.quarantine.is_none(), outcome) {
            (true, CaseOutcome::Failed(_)) => Some("failed unexpectedly"),
            (false, CaseOutcome::Answered(_)) => Some("is quarantined but now answers normally"),
            _ => None,
        };
        if let Some(reason) = is_blocked {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                format!("case {} {reason} while recording: {outcome:?}", case.id),
            )
            .into());
        }
    }
    Ok(())
}

fn batch_for(cases: &[crate::corpus::Case]) -> Result<Batch, BatchFailure> {
    let entries = cases
        .iter()
        .map(|case| BatchEntry {
            id: case.id.clone(),
            query: case.query.clone(),
        })
        .collect();
    Batch::new(entries).map_err(|error| BatchFailure::PinMismatch(error.to_string()))
}

fn remove_stale_expected(dir: &Dir, case_set: &CaseSet) -> Result<(), Box<dyn Error>> {
    let expected = dir.open_dir("expected")?;
    for raw_entry in expected.entries()? {
        let entry = raw_entry?;
        let name = entry.file_name().into_string().map_err(|_| {
            std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "an expected file name is not UTF-8",
            )
        })?;
        let is_json = Utf8Path::new(&name)
            .extension()
            .is_some_and(|extension| extension.eq_ignore_ascii_case("json"));
        if !is_json {
            continue;
        }
        if !case_set.case_files.iter().any(|file| file == &name) {
            dir.remove_file(format!("expected/{name}"))?;
        }
    }
    Ok(())
}

fn write_expected_files(
    dir: &Dir,
    case_set: &CaseSet,
    answers: &crate::domain::BatchAnswers,
) -> Result<(), Box<dyn Error>> {
    for (file, cases) in &case_set.cases_by_file {
        let mut records = Vec::new();
        for case in cases {
            let outcome = answers
                .get(&case.id)
                .ok_or_else(|| missing_answer(&case.id))?;
            records.push(ExpectedRecord {
                id: case.id.clone(),
                query_sha256: sha256_hex(&case.query.canonical_bytes()?),
                answer: outcome_value(outcome)?,
            });
        }
        let text = serde_json::to_string_pretty(&records)?;
        dir.write(format!("expected/{file}"), format!("{text}\n"))?;
    }
    Ok(())
}

fn missing_answer(id: &CaseId) -> std::io::Error {
    std::io::Error::new(
        std::io::ErrorKind::InvalidData,
        format!("the oracle returned no outcome for case {id}"),
    )
}

fn seal_corpus(dir: &Dir, case_set: &CaseSet) -> Result<BTreeMap<String, String>, Box<dyn Error>> {
    let mut seal = BTreeMap::new();
    for file in &case_set.case_files {
        for prefix in ["cases", "expected"] {
            let path = format!("{prefix}/{file}");
            let bytes = read_file(dir, &path)?;
            seal.insert(path, sha256_hex(&bytes));
        }
    }
    Ok(seal)
}

fn read_file(dir: &Dir, path: &str) -> Result<Vec<u8>, Box<dyn Error>> { Ok(dir.read(path)?) }

/// Reports the build directory the recorder expects.
#[must_use]
pub(crate) fn build_directory() -> Utf8PathBuf { repository_root().join("target/galen-oracle") }

#[cfg(test)]
mod tests {
    //! Recording validation tests.

    use camino::Utf8PathBuf;
    use cap_std::{ambient_authority, fs::Dir};
    use tempfile::TempDir;

    use super::{batch_for, ensure_recordable, record_answers, remove_stale_expected};
    use crate::{
        corpus::{CaseSet, Corpus, default_corpus_root},
        domain::{BatchAnswers, CaseFailure, CaseOutcome, Oracle, OracleAnswer, SyntaxAnswer},
        recorded::RecordedOracle,
        structure::NormalizedStructure,
        test_support::{copy_corpus_to, required, required_context},
    };

    fn failed_answers(case_set: &CaseSet) -> BatchAnswers {
        let batch = required(batch_for(&case_set.cases));
        BatchAnswers::fail_all(
            &batch,
            &CaseFailure::ProtocolViolation {
                detail: "malformed response".to_owned(),
            },
        )
    }

    #[test]
    fn a_non_quarantined_case_failure_blocks_recording() {
        let case_set = required(CaseSet::load(&default_corpus_root()));
        let answers = failed_answers(&case_set);
        assert!(
            ensure_recordable(&case_set, &answers).is_err(),
            "an unquarantined case failure must stop recording"
        );
    }

    #[test]
    fn a_quarantined_case_that_answers_normally_blocks_recording() {
        let mut case_set = required(CaseSet::load(&default_corpus_root()));
        let Some(quarantined) = case_set.cases.first_mut() else {
            panic!("the corpus should have a case");
        };
        quarantined.quarantine = Some("under investigation".to_owned());
        let batch = required(batch_for(&case_set.cases));
        let answers = BatchAnswers::build(&batch, |_| {
            CaseOutcome::Answered(OracleAnswer::Syntax(SyntaxAnswer::Accepted {
                structure: NormalizedStructure::Visible,
            }))
        });
        assert!(
            ensure_recordable(&case_set, &answers).is_err(),
            "a quarantined case that answers normally must stop recording"
        );
    }

    #[test]
    fn a_quarantined_case_failure_is_recordable() {
        let mut case_set = required(CaseSet::load(&default_corpus_root()));
        for case in &mut case_set.cases {
            case.quarantine = Some("malformed response under test".to_owned());
        }
        let answers = failed_answers(&case_set);
        assert!(
            ensure_recordable(&case_set, &answers).is_ok(),
            "quarantined failures may be recorded"
        );
    }

    #[test]
    fn recording_removes_expected_files_without_a_case_file() {
        let case_set = required(CaseSet::load(&default_corpus_root()));
        let temp = required_context(TempDir::new(), "cannot create temp dir");
        let root = required_context(
            Utf8PathBuf::try_from(temp.path().to_path_buf()),
            "temporary path should be UTF-8",
        );
        required_context(
            Dir::create_ambient_dir_all(root.join("expected"), ambient_authority()),
            "cannot create the expected directory",
        );
        let dir = required_context(
            Dir::open_ambient_dir(&root, ambient_authority()),
            "cannot open the temporary corpus",
        );
        let Some(current) = case_set.case_files.first() else {
            panic!("the corpus should have a case file");
        };
        required_context(
            dir.write("expected/stale.json", "{}\n"),
            "cannot write the stale expected file",
        );
        required_context(
            dir.write(format!("expected/{current}"), "{}\n"),
            "cannot write the current expected file",
        );
        required_context(
            remove_stale_expected(&dir, &case_set),
            "cannot remove stale expected files",
        );
        assert!(
            !dir.exists("expected/stale.json"),
            "an expected file without a case file should be removed"
        );
        assert!(
            dir.exists(format!("expected/{current}")),
            "an expected file with a case file should be kept"
        );
    }

    #[test]
    fn recording_a_renamed_case_keeps_the_expected_set_loadable() {
        let source = required(Corpus::load(&default_corpus_root()));
        let temp = required_context(TempDir::new(), "cannot create temp dir");
        let root = required_context(
            Utf8PathBuf::try_from(temp.path().to_path_buf()),
            "temporary path should be UTF-8",
        );
        required_context(copy_corpus_to(&root), "cannot copy the corpus");
        let dir = required_context(
            Dir::open_ambient_dir(&root, ambient_authority()),
            "cannot open the copied corpus",
        );
        required_context(
            dir.rename("cases/visible.json", &dir, "cases/visibility.json"),
            "cannot rename the case file",
        );
        required_context(
            dir.write("expected/notes.txt", "keep me"),
            "cannot write the non-JSON file",
        );
        let case_set = required(CaseSet::load(&root));
        let batch = required(batch_for(&case_set.cases));
        let answers = required(RecordedOracle::from_corpus(&source).answer(&batch));
        let pin = source.manifest.oracle.clone();
        let header = crate::classify::Header {
            protocol: pin.protocol.clone(),
            galen_version: pin.galen_version.clone(),
            java_feature: pin.java_feature,
            java_version: source.manifest.runtime.version.clone(),
            java_vendor: source.manifest.runtime.vendor.clone(),
            properties: pin.properties.clone(),
            locale: pin.locale.clone(),
            time_zone: pin.time_zone.clone(),
            encoding: pin.encoding.clone(),
            section_filter: pin.section_filter.clone(),
        };
        required(record_answers(
            &root,
            &case_set,
            &answers,
            super::RecordedIdentity {
                header: &header,
                expectation: pin,
            },
        ));
        let loaded = required(Corpus::load(&root));
        assert!(
            loaded
                .cases
                .iter()
                .any(|case| case.id.as_str() == "visible-present"),
            "the recorded rename should keep every case loadable"
        );
        assert!(
            !dir.exists("expected/visible.json"),
            "the stale expected file should be removed"
        );
        assert!(
            dir.exists("expected/visibility.json"),
            "the renamed expected file should be written"
        );
        assert!(
            dir.exists("expected/notes.txt"),
            "non-JSON files under expected should be kept"
        );
    }
}
