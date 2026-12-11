//! Shared setup for tests that tamper with copies of the corpus.
//!
//! Copying the committed corpus and editing one JSON record is common to the
//! integrity tests and the behavioural scenario that proves a hand edit breaks
//! the seal. Keeping the mechanics here means each test states only the change
//! it makes and the error it expects.

use std::{error::Error, io};

use camino::Utf8Path;
use cap_std::{ambient_authority, fs::Dir};
use serde_json::Value;

use crate::{corpus::default_corpus_root, manifest::sha256_hex};

/// Returns the value of a fallible fixture, panicking in a test on failure.
pub(crate) fn required<T, E: std::fmt::Debug>(result: Result<T, E>) -> T {
    match result {
        Ok(value) => value,
        Err(error) => panic!("required fixture failed: {error:?}"),
    }
}

/// Returns the value of a fallible fixture with its own failure context.
pub(crate) fn required_context<T, E: std::fmt::Debug>(result: Result<T, E>, context: &str) -> T {
    match result {
        Ok(value) => value,
        Err(error) => panic!("{context}: {error:?}"),
    }
}

/// Returns an optional fixture value, panicking in a test when it is absent.
pub(crate) fn required_option<T>(value: Option<T>, message: &str) -> T {
    required(value.ok_or(message))
}

/// Copies the committed corpus into an empty target directory.
pub(crate) fn copy_corpus_to(target: &Utf8Path) -> Result<(), Box<dyn Error>> {
    copy_dir(&default_corpus_root(), target)
}

fn copy_dir(source_path: &Utf8Path, target_path: &Utf8Path) -> Result<(), Box<dyn Error>> {
    Dir::create_ambient_dir_all(target_path, ambient_authority())?;
    let source = Dir::open_ambient_dir(source_path, ambient_authority())?;
    let target = Dir::open_ambient_dir(target_path, ambient_authority())?;
    for raw_entry in source.entries()? {
        let entry = raw_entry?;
        let name = entry.file_name().into_string().map_err(|_| {
            io::Error::new(io::ErrorKind::InvalidData, "non-UTF-8 corpus file name")
        })?;
        if entry.file_type()?.is_dir() {
            copy_dir(&source_path.join(&name), &target_path.join(&name))?;
        } else {
            source.copy(&name, &target, &name)?;
        }
    }
    Ok(())
}

/// Reads one JSON document from a corpus copy.
pub(crate) fn read_json(path: &Utf8Path) -> Result<Value, Box<dyn Error>> {
    Ok(serde_json::from_str(&read_text(path)?)?)
}

/// Writes one JSON document in the same stable form the corpus uses.
pub(crate) fn write_json(path: &Utf8Path, value: &Value) -> Result<(), Box<dyn Error>> {
    write_text(path, &format!("{}\n", serde_json::to_string_pretty(value)?))
}

fn read_text(path: &Utf8Path) -> Result<String, Box<dyn Error>> {
    let (dir, name) = parent_and_name(path)?;
    Ok(dir.read_to_string(name)?)
}

fn write_text(path: &Utf8Path, text: &str) -> Result<(), Box<dyn Error>> {
    let (dir, name) = parent_and_name(path)?;
    dir.write(name, text)?;
    Ok(())
}

/// Splits a path into its ambient directory and file name.
fn parent_and_name(path: &Utf8Path) -> Result<(Dir, &str), Box<dyn Error>> {
    let parent = path.parent().ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("{path} has no parent directory"),
        )
    })?;
    let name = path.file_name().ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("{path} has no file name"),
        )
    })?;
    Ok((Dir::open_ambient_dir(parent, ambient_authority())?, name))
}

/// Returns a mutable case with the given identifier.
pub(crate) fn find_case<'a>(cases: &'a mut [Value], id: &str) -> &'a mut Value {
    let Some(case) = cases.iter_mut().find(|case| case_id(case) == id) else {
        panic!("the fixture should contain case {id}");
    };
    case
}

/// Returns the identifier of a JSON record, or an empty string.
pub(crate) fn case_id(value: &Value) -> &str {
    value.get("id").and_then(Value::as_str).unwrap_or("")
}

/// Edits one case file in a corpus copy.
pub(crate) fn edit_cases(
    root: &Utf8Path,
    file: &str,
    edit: impl FnOnce(&mut Vec<Value>),
) -> Result<(), Box<dyn Error>> {
    edit_array(root, "cases", file, edit)
}

/// Edits one expected file in a corpus copy.
pub(crate) fn edit_expected(
    root: &Utf8Path,
    file: &str,
    edit: impl FnOnce(&mut Vec<Value>),
) -> Result<(), Box<dyn Error>> {
    edit_array(root, "expected", file, edit)
}

fn edit_array(
    root: &Utf8Path,
    subdir: &str,
    file: &str,
    edit: impl FnOnce(&mut Vec<Value>),
) -> Result<(), Box<dyn Error>> {
    let path = root.join(subdir).join(file);
    let mut values = array_at(&path)?;
    edit(&mut values);
    write_json(&path, &Value::Array(values))
}

fn array_at(path: &Utf8Path) -> Result<Vec<Value>, Box<dyn Error>> {
    read_json(path)?.as_array().cloned().ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            format!("{path} is not a JSON array"),
        )
        .into()
    })
}

/// Recomputes the seal over every case and expected file in a corpus copy.
pub(crate) fn reseal(root: &Utf8Path) -> Result<(), Box<dyn Error>> {
    let mut manifest = read_json(&root.join("manifest.json"))?;
    let mut seal = serde_json::Map::new();
    for subdir in ["cases", "expected"] {
        seal_subdir(root, subdir, &mut seal)?;
    }
    if let Some(object) = manifest.as_object_mut() {
        object.insert("seal".to_owned(), Value::Object(seal));
    }
    write_json(&root.join("manifest.json"), &manifest)
}

fn seal_subdir(
    root: &Utf8Path,
    subdir: &str,
    seal: &mut serde_json::Map<String, Value>,
) -> Result<(), Box<dyn Error>> {
    let dir = Dir::open_ambient_dir(root.join(subdir), ambient_authority())?;
    for raw_entry in dir.entries()? {
        let entry = raw_entry?;
        let name = entry
            .file_name()
            .into_string()
            .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "non-UTF-8 file name"))?;
        if is_json_name(&name) {
            let bytes = dir.read(&name)?;
            let relative = format!("{subdir}/{name}");
            seal.insert(relative, Value::String(sha256_hex(&bytes)));
        }
    }
    Ok(())
}

fn is_json_name(name: &str) -> bool {
    Utf8Path::new(name)
        .extension()
        .is_some_and(|extension| extension.eq_ignore_ascii_case("json"))
}
