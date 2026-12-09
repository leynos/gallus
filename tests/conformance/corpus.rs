//! Loading the committed corpus and enforcing its integrity.
//!
//! The corpus is test data and oracle-written records. Loading checks that
//! every case has an origin and a licence, every `core` case has an author's
//! prediction, every case has exactly one expected record and the reverse, and
//! the manifest's seal matches the bytes of every case file and expected file.
//! Each expected record's query digest must also match its case's whole query,
//! observation included, so an answer cannot be silently reattached to a
//! different question.

use std::collections::BTreeMap;

use camino::{Utf8Path, Utf8PathBuf};
use cap_std::{ambient_authority, fs::Dir};
use serde::{Deserialize, de::DeserializeOwned};

pub(crate) use crate::corpus_check::CorpusError;
use crate::{
    corpus_check::{validate_cases, validate_expected},
    domain::{Batch, BatchEntry, CaseId, CaseOutcome, Disposition, Prediction, Query},
    manifest::{CORPUS_FORMAT, Manifest, sha256_hex},
};

/// Returns the default corpus root for this checkout.
#[must_use]
pub(crate) fn default_corpus_root() -> Utf8PathBuf {
    Utf8PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/conformance/corpus/galen-core-v1")
}

/// Where a case came from.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub(crate) enum Origin {
    /// Written for this repository.
    Synthetic,
    /// Derived from an upstream file.
    Upstream {
        /// The upstream repository.
        repository: String,
        /// The upstream commit.
        commit: String,
        /// The upstream path.
        path: String,
        /// What this repository changed.
        changes: String,
    },
}

/// Whether a semantic case can be compared by the integer reference model.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Modelling {
    /// The reference model evaluates the case.
    #[default]
    Modelled,
    /// The case is recorded for later tasks and excluded from model
    /// comparison.
    Unmodelled,
}

/// One corpus case.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub(crate) struct Case {
    /// The unique case identifier.
    pub(crate) id: CaseId,
    /// Core claim or recorded quirk.
    pub(crate) disposition: Disposition,
    /// Feature tags.
    #[serde(default)]
    pub(crate) tags: Vec<String>,
    /// Where the case came from.
    pub(crate) origin: Origin,
    /// The covering licence.
    pub(crate) licence: String,
    /// The question asked of the oracle.
    pub(crate) query: Query,
    /// The author's prediction, required for `core` cases.
    #[serde(default)]
    pub(crate) prediction: Option<Prediction>,
    /// Model coverage.
    #[serde(default)]
    pub(crate) modelling: Modelling,
    /// Why the case is quarantined, when it is.
    #[serde(default)]
    pub(crate) quarantine: Option<String>,
}

impl Case {
    /// Reports whether the case is excluded from comparison counts.
    #[must_use]
    pub(crate) fn is_excluded(&self) -> bool {
        self.quarantine.is_some()
            || self.disposition == Disposition::Quirk
            || self.modelling == Modelling::Unmodelled
    }
}

/// One recorded answer.
#[derive(Debug, Clone, Deserialize, serde::Serialize)]
pub(crate) struct ExpectedRecord {
    /// The case identifier.
    pub(crate) id: CaseId,
    /// The digest of the canonical whole query.
    pub(crate) query_sha256: String,
    /// The recorded answer or case failure.
    pub(crate) answer: serde_json::Value,
}

/// The case files, before expected records are consulted.
#[derive(Debug, Clone)]
pub(crate) struct CaseSet {
    /// Case files in sorted order.
    pub(crate) case_files: Vec<String>,
    /// Every case, in file order.
    pub(crate) cases: Vec<Case>,
    /// Cases grouped by their file name.
    pub(crate) cases_by_file: BTreeMap<String, Vec<Case>>,
}

impl CaseSet {
    /// Loads and validates the case files without requiring a seal.
    pub(crate) fn load(root: &Utf8Path) -> Result<Self, CorpusError> {
        let dir = open(root)?;
        let case_files = json_files(&dir, "cases")?;
        let mut cases = Vec::new();
        let mut cases_by_file = BTreeMap::new();
        for file in &case_files {
            let path = format!("cases/{file}");
            let file_cases = read_json::<Vec<Case>>(&dir, &path)?;
            cases.extend(file_cases.iter().cloned());
            cases_by_file.insert(file.clone(), file_cases);
        }
        validate_cases(&cases)?;
        Ok(Self {
            case_files,
            cases,
            cases_by_file,
        })
    }
}

/// A loaded, verified corpus.
#[derive(Debug, Clone)]
pub(crate) struct Corpus {
    /// Every case, in file order.
    pub(crate) cases: Vec<Case>,
    /// The manifest, including the seal.
    pub(crate) manifest: Manifest,
    answers: BTreeMap<CaseId, CaseOutcome>,
}

impl Corpus {
    /// Loads and verifies the whole corpus.
    pub(crate) fn load(root: &Utf8Path) -> Result<Self, CorpusError> {
        let dir = open(root)?;
        let manifest = read_json::<Manifest>(&dir, "manifest.json")?;
        if manifest.format != CORPUS_FORMAT {
            return Err(CorpusError::FormatMismatch {
                found: manifest.format,
                expected: CORPUS_FORMAT.to_owned(),
            });
        }
        verify_pin(&manifest)?;
        let case_files = json_files(&dir, "cases")?;
        let expected_files = json_files(&dir, "expected")?;
        if case_files != expected_files {
            return Err(CorpusError::FileSetMismatch {
                detail: format!("cases {case_files:?}, expected {expected_files:?}"),
            });
        }
        let contents = read_sealed(&dir, &case_files, &manifest)?;
        let mut cases = Vec::new();
        let mut expected = Vec::new();
        for file in &case_files {
            let case_path = format!("cases/{file}");
            let expected_path = format!("expected/{file}");
            cases.extend(parse_json::<Vec<Case>>(&contents, &case_path)?);
            expected.extend(parse_json::<Vec<ExpectedRecord>>(
                &contents,
                &expected_path,
            )?);
        }
        validate_cases(&cases)?;
        let answers = validate_expected(&cases, &expected)?;
        Ok(Self {
            cases,
            manifest,
            answers,
        })
    }

    /// Returns the recorded outcome for one case.
    #[must_use]
    pub(crate) fn answer(&self, id: &CaseId) -> Option<&CaseOutcome> { self.answers.get(id) }

    /// Builds a batch of every case in corpus order.
    pub(crate) fn batch(&self) -> Result<Batch, CorpusError> {
        let entries = self
            .cases
            .iter()
            .map(|case| BatchEntry {
                id: case.id.clone(),
                query: case.query.clone(),
            })
            .collect();
        Batch::new(entries).map_err(|error| match error {
            crate::domain::BatchError::DuplicateId(id) => CorpusError::DuplicateCase(id),
        })
    }

    /// Returns the recorded answers keyed by case identifier.
    #[must_use]
    pub(crate) fn recorded_answers(&self) -> BTreeMap<CaseId, CaseOutcome> { self.answers.clone() }
}

/// Checks the manifest's adapter and checksum-list digests against the tree.
///
/// This is the Java-free half of the pin: it catches a changed adapter or a
/// changed jar list without needing a built oracle. The jars themselves are
/// verified by the live tier.
fn verify_pin(manifest: &Manifest) -> Result<(), CorpusError> {
    let repository = Utf8PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let adapter =
        crate::pin::adapter_sources_digest_at(&repository).map_err(|error| pin_error(&error))?;
    if adapter != manifest.oracle.adapter_sha256 {
        return Err(CorpusError::PinMismatch {
            detail: format!(
                "adapter sources are {adapter}, the manifest records {}",
                manifest.oracle.adapter_sha256
            ),
        });
    }
    let checksums =
        crate::pin::checksums_digest_at(&repository).map_err(|error| pin_error(&error))?;
    if checksums != manifest.oracle.sha256sums_sha256 {
        return Err(CorpusError::PinMismatch {
            detail: format!(
                "SHA256SUMS is {checksums}, the manifest records {}",
                manifest.oracle.sha256sums_sha256
            ),
        });
    }
    Ok(())
}

fn pin_error(error: &crate::domain::BatchFailure) -> CorpusError {
    CorpusError::PinMismatch {
        detail: error.to_string(),
    }
}

fn open(root: &Utf8Path) -> Result<Dir, CorpusError> {
    Dir::open_ambient_dir(root.as_std_path(), ambient_authority()).map_err(|source| {
        CorpusError::Io {
            path: root.to_string(),
            source,
        }
    })
}

fn json_files(dir: &Dir, subdir: &str) -> Result<Vec<String>, CorpusError> {
    let sub = dir.open_dir(subdir).map_err(|source| CorpusError::Io {
        path: subdir.to_owned(),
        source,
    })?;
    let entries = sub.entries().map_err(|source| CorpusError::Io {
        path: subdir.to_owned(),
        source,
    })?;
    let mut names = Vec::new();
    for raw_entry in entries {
        let entry = raw_entry.map_err(|source| CorpusError::Io {
            path: subdir.to_owned(),
            source,
        })?;
        let is_file = entry
            .file_type()
            .map_err(|source| CorpusError::Io {
                path: subdir.to_owned(),
                source,
            })?
            .is_file();
        let name = entry
            .file_name()
            .into_string()
            .map_err(|_| CorpusError::Io {
                path: subdir.to_owned(),
                source: std::io::Error::new(
                    std::io::ErrorKind::InvalidData,
                    "a corpus file name is not UTF-8",
                ),
            })?;
        let is_json = Utf8Path::new(&name)
            .extension()
            .is_some_and(|extension| extension.eq_ignore_ascii_case("json"));
        if is_file && is_json {
            names.push(name);
        }
    }
    names.sort();
    Ok(names)
}

fn read_sealed(
    dir: &Dir,
    case_files: &[String],
    manifest: &Manifest,
) -> Result<BTreeMap<String, String>, CorpusError> {
    let contents = read_sealed_contents(dir, case_files, manifest)?;
    check_seal_matches_manifest(&contents, manifest)?;
    Ok(contents)
}

fn read_sealed_contents(
    dir: &Dir,
    case_files: &[String],
    manifest: &Manifest,
) -> Result<BTreeMap<String, String>, CorpusError> {
    let mut contents = BTreeMap::new();
    for file in case_files {
        for prefix in ["cases", "expected"] {
            let (path, text) = read_sealed_file(dir, manifest, prefix, file)?;
            contents.insert(path, text);
        }
    }
    Ok(contents)
}

fn read_sealed_file(
    dir: &Dir,
    manifest: &Manifest,
    prefix: &str,
    file: &str,
) -> Result<(String, String), CorpusError> {
    let path = format!("{prefix}/{file}");
    let bytes = dir.read(&path).map_err(|source| CorpusError::Io {
        path: path.clone(),
        source,
    })?;
    let actual = sha256_hex(&bytes);
    let recorded = manifest
        .seal
        .get(&path)
        .ok_or_else(|| CorpusError::MissingSealEntry(path.clone()))?;
    if recorded != &actual {
        return Err(CorpusError::BrokenSeal {
            path: path.clone(),
            recorded: recorded.clone(),
            actual,
        });
    }
    let text = String::from_utf8(bytes).map_err(|error| CorpusError::Json {
        path: path.clone(),
        message: format!("not UTF-8: {error}"),
    })?;
    Ok((path, text))
}

fn check_seal_matches_manifest(
    contents: &BTreeMap<String, String>,
    manifest: &Manifest,
) -> Result<(), CorpusError> {
    for path in contents.keys() {
        if !manifest.seal.contains_key(path) {
            return Err(CorpusError::UnexpectedSealEntry(path.clone()));
        }
    }
    for path in manifest.seal.keys() {
        if !contents.contains_key(path) {
            return Err(CorpusError::UnexpectedSealEntry(path.clone()));
        }
    }
    Ok(())
}

fn read_json<T: DeserializeOwned>(dir: &Dir, path: &str) -> Result<T, CorpusError> {
    let bytes = dir.read(path).map_err(|source| CorpusError::Io {
        path: path.to_owned(),
        source,
    })?;
    serde_json::from_slice(&bytes).map_err(|error| CorpusError::Json {
        path: path.to_owned(),
        message: error.to_string(),
    })
}

fn parse_json<T: DeserializeOwned>(
    contents: &BTreeMap<String, String>,
    path: &str,
) -> Result<T, CorpusError> {
    let text = contents.get(path).ok_or_else(|| CorpusError::Io {
        path: path.to_owned(),
        source: std::io::Error::new(std::io::ErrorKind::NotFound, "missing sealed file"),
    })?;
    serde_json::from_str(text).map_err(|error| CorpusError::Json {
        path: path.to_owned(),
        message: error.to_string(),
    })
}
