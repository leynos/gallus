//! Reads and verifies the corpus seal without Java.
//!
//! Every case and expected file must match its recorded digest, and the seal
//! must name exactly the files that exist. These checks are independent of the
//! semantic validators so a hand edit fails even before they run.

use std::collections::BTreeMap;

use cap_std::fs::Dir;

use crate::{
    corpus_check::CorpusError,
    manifest::{Manifest, sha256_hex},
};

pub(crate) fn read_sealed(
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
    ensure_sealed(contents.keys(), |path| manifest.seal.contains_key(path))?;
    ensure_sealed(manifest.seal.keys(), |path| contents.contains_key(path))
}

fn ensure_sealed<'a>(
    paths: impl Iterator<Item = &'a String>,
    is_recorded: impl Fn(&str) -> bool,
) -> Result<(), CorpusError> {
    paths
        .into_iter()
        .find(|path| !is_recorded(path.as_str()))
        .map_or(Ok(()), |path| {
            Err(CorpusError::UnexpectedSealEntry(path.clone()))
        })
}
