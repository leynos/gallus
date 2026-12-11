//! Verification of the oracle build against its committed pin.
//!
//! Every launch re-hashes every jar on the class path and every tracked
//! adapter source. The jar set must match `tools/galen-oracle/SHA256SUMS` in
//! both directions: a changed jar, a missing jar, and an extra jar are all
//! `pin_mismatch`. The aggregate digests are compared with the manifest before
//! the child starts, so a stale build cannot answer a live question.

use std::collections::{BTreeMap, BTreeSet};

use camino::Utf8Path;
use cap_std::{ambient_authority, fs::Dir};

use crate::{
    domain::BatchFailure,
    manifest::{aggregate_digest, sha256_hex},
};

/// Relative path of the committed jar checksums.
pub(crate) const SHA256SUMS: &str = "tools/galen-oracle/SHA256SUMS";
/// Relative path of the adapter sources.
pub(crate) const ADAPTER_SOURCES: &str = "tools/galen-oracle/src/main/java";
/// Relative path of the adapter build definition.
pub(crate) const ADAPTER_POM: &str = "tools/galen-oracle/pom.xml";

/// The aggregate digests of a verified oracle build.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct PinDigests {
    /// Aggregate digest of the jar set.
    pub(crate) classpath: String,
    /// Aggregate digest of the tracked adapter sources.
    pub(crate) adapter: String,
    /// Digest of the committed jar checksum list.
    pub(crate) checksums: String,
}

/// Verifies the build and returns its aggregate digests.
pub(crate) fn compute(
    repository_root: &Utf8Path,
    build_dir: &Utf8Path,
) -> Result<PinDigests, BatchFailure> {
    let repository = open(repository_root, "the repository root")?;
    let build = open(
        build_dir,
        "the oracle build directory (run `make oracle-build`)",
    )?;
    if !build.exists("classes") {
        return Err(BatchFailure::OracleUnavailable(format!(
            "{build_dir} has no compiled adapter classes; run `make oracle-build`"
        )));
    }
    let classpath = verify_class_path(&repository, &build, repository_root)?;
    let adapter = adapter_sources_digest(&repository)?;
    let checksums = checksums_digest(&repository)?;
    Ok(PinDigests {
        classpath,
        adapter,
        checksums,
    })
}

fn open(path: &Utf8Path, label: &str) -> Result<Dir, BatchFailure> {
    Dir::open_ambient_dir(path.as_std_path(), ambient_authority()).map_err(|error| {
        BatchFailure::OracleUnavailable(format!("cannot open {label} {path}: {error}"))
    })
}

fn verify_class_path(
    repository: &Dir,
    build: &Dir,
    build_dir: &Utf8Path,
) -> Result<String, BatchFailure> {
    let lib = build.open_dir("lib").map_err(|error| {
        BatchFailure::OracleUnavailable(format!("cannot open {build_dir}/lib: {error}"))
    })?;
    let recorded = read_sums(repository)?;
    let mut entries = Vec::new();
    let mut actual_names = BTreeSet::new();
    for raw_entry in lib.entries().map_err(|error| {
        BatchFailure::OracleUnavailable(format!("cannot list {build_dir}/lib: {error}"))
    })? {
        let entry = raw_entry.map_err(|error| {
            BatchFailure::OracleUnavailable(format!("cannot list {build_dir}/lib: {error}"))
        })?;
        let name = entry
            .file_name()
            .into_string()
            .map_err(|_| BatchFailure::PinMismatch("a jar name is not UTF-8".to_owned()))?;
        let is_file = entry
            .file_type()
            .map_err(|error| BatchFailure::PinMismatch(format!("cannot stat {name}: {error}")))?
            .is_file();
        let is_jar = Utf8Path::new(&name)
            .extension()
            .is_some_and(|extension| extension.eq_ignore_ascii_case("jar"));
        if !is_file || !is_jar {
            continue;
        }
        actual_names.insert(name.clone());
        let bytes = lib
            .read(&name)
            .map_err(|error| BatchFailure::PinMismatch(format!("cannot read {name}: {error}")))?;
        let digest = sha256_hex(&bytes);
        let expected = recorded
            .get(&name)
            .ok_or_else(|| BatchFailure::PinMismatch(format!("{name} is not in SHA256SUMS")))?;
        if expected != &digest {
            return Err(BatchFailure::PinMismatch(format!(
                "{name} has digest {digest}, SHA256SUMS records {expected}"
            )));
        }
        entries.push((name, digest));
    }
    for name in recorded.keys() {
        if !actual_names.contains(name) {
            return Err(BatchFailure::PinMismatch(format!(
                "SHA256SUMS names {name}, which is not in the class path"
            )));
        }
    }
    Ok(aggregate_digest(&entries))
}

fn is_malformed_entry(digest: &str, name: &str) -> bool {
    digest.len() != 64 || contains_separator(name)
}

fn contains_separator(name: &str) -> bool { name.contains('/') || name.contains('\\') }

fn read_sums(repository: &Dir) -> Result<BTreeMap<String, String>, BatchFailure> {
    let text = repository
        .read_to_string(SHA256SUMS)
        .map_err(|error| BatchFailure::PinMismatch(format!("cannot read {SHA256SUMS}: {error}")))?;
    let mut sums = BTreeMap::new();
    for line in text.lines().filter(|line| !line.trim().is_empty()) {
        let mut fields = line.split_whitespace();
        let digest = fields
            .next()
            .ok_or_else(|| BatchFailure::PinMismatch(format!("malformed line in {SHA256SUMS}")))?;
        let recorded_name = fields
            .next()
            .ok_or_else(|| BatchFailure::PinMismatch(format!("malformed line in {SHA256SUMS}")))?;
        let name = recorded_name.strip_prefix('*').unwrap_or(recorded_name);
        if is_malformed_entry(digest, name) {
            return Err(BatchFailure::PinMismatch(format!(
                "malformed line in {SHA256SUMS}: {line:?}"
            )));
        }
        if sums.insert(name.to_owned(), digest.to_owned()).is_some() {
            return Err(BatchFailure::PinMismatch(format!(
                "{SHA256SUMS} records {name} twice"
            )));
        }
    }
    if sums.is_empty() {
        return Err(BatchFailure::PinMismatch(format!("{SHA256SUMS} is empty")));
    }
    Ok(sums)
}

/// Returns the digest of the adapter sources without needing a built oracle.
pub(crate) fn adapter_sources_digest_at(
    repository_root: &Utf8Path,
) -> Result<String, BatchFailure> {
    let repository = open(repository_root, "the repository root")?;
    adapter_sources_digest(&repository)
}

/// Returns the digest of the committed jar checksum list.
pub(crate) fn checksums_digest_at(repository_root: &Utf8Path) -> Result<String, BatchFailure> {
    let repository = open(repository_root, "the repository root")?;
    checksums_digest(&repository)
}

fn checksums_digest(repository: &Dir) -> Result<String, BatchFailure> {
    let bytes = repository
        .read(SHA256SUMS)
        .map_err(|error| BatchFailure::PinMismatch(format!("cannot read {SHA256SUMS}: {error}")))?;
    Ok(sha256_hex(&bytes))
}

fn adapter_sources_digest(repository: &Dir) -> Result<String, BatchFailure> {
    if !repository.exists(ADAPTER_SOURCES) {
        return Err(BatchFailure::PinMismatch(format!(
            "adapter sources are missing at {ADAPTER_SOURCES}"
        )));
    }
    let mut entries = Vec::new();
    walk_java(repository, ADAPTER_SOURCES, &mut entries)?;
    let pom = repository.read(ADAPTER_POM).map_err(|error| {
        BatchFailure::PinMismatch(format!("cannot read {ADAPTER_POM}: {error}"))
    })?;
    entries.push((ADAPTER_POM.to_owned(), sha256_hex(&pom)));
    Ok(aggregate_digest(&entries))
}

fn walk_java(
    root: &Dir,
    path: &str,
    entries: &mut Vec<(String, String)>,
) -> Result<(), BatchFailure> {
    let dir = root
        .open_dir(path)
        .map_err(|error| BatchFailure::PinMismatch(format!("cannot open {path}: {error}")))?;
    for raw_entry in dir
        .entries()
        .map_err(|error| BatchFailure::PinMismatch(format!("cannot list {path}: {error}")))?
    {
        let entry = raw_entry
            .map_err(|error| BatchFailure::PinMismatch(format!("cannot list {path}: {error}")))?;
        let name = entry.file_name().into_string().map_err(|_| {
            BatchFailure::PinMismatch(format!("a file name under {path} is not UTF-8"))
        })?;
        let child = format!("{path}/{name}");
        let file_type = entry
            .file_type()
            .map_err(|error| BatchFailure::PinMismatch(format!("cannot stat {child}: {error}")))?;
        if file_type.is_dir() {
            walk_java(root, &child, entries)?;
        } else if file_type.is_file()
            && Utf8Path::new(&name)
                .extension()
                .is_some_and(|extension| extension.eq_ignore_ascii_case("java"))
        {
            let bytes = root.read(&child).map_err(|error| {
                BatchFailure::PinMismatch(format!("cannot read {child}: {error}"))
            })?;
            entries.push((child, sha256_hex(&bytes)));
        }
    }
    Ok(())
}
