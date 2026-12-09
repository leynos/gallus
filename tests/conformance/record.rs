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
    domain::{Batch, BatchEntry, BatchFailure, CaseId, outcome_value},
    java::JavaOracle,
    manifest::{CORPUS_FORMAT, Manifest, OraclePin, PROFILE, RuntimeInfo, sha256_hex},
    pin,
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
    let dir = Dir::open_ambient_dir(corpus_root.as_std_path(), ambient_authority())?;
    dir.create_dir_all("expected")?;
    remove_stale_expected(&dir, &case_set)?;
    write_expected_files(&dir, &case_set, &answers)?;
    let seal = seal_corpus(&dir, &case_set)?;
    let manifest = Manifest {
        format: CORPUS_FORMAT.to_owned(),
        profile: PROFILE.to_owned(),
        oracle: expectation,
        runtime: RuntimeInfo::from_header(&header),
        seal,
    };
    dir.write(
        "manifest.json",
        format!("{}\n", serde_json::to_string_pretty(&manifest)?),
    )?;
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
