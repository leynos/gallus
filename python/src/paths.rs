//! Executable and working-directory resolution for the Python pool.
//!
//! Callers may pass relative executable or Chrome paths. Each case runs with
//! its temporary directory as the subprocess working directory, so this module
//! resolves paths against the process working directory at construction time
//! instead of letting them resolve beneath a case directory.

use std::path::{Path, PathBuf};

use pyo3::prelude::*;

/// Looks up `agent-browser` through Python's `shutil.which`.
pub(crate) fn which_agent_browser(py: Python<'_>) -> PyResult<Option<String>> {
    let found = py
        .import("shutil")?
        .call_method1("which", ("agent-browser",))?;
    if found.is_none() {
        return Ok(None);
    }
    found.extract::<String>().map(Some)
}

/// Resolves a supplied or discovered executable path against `current_dir`.
///
/// # Errors
///
/// Returns the configuration message when no executable was supplied or
/// discovered.
pub(crate) fn resolve_executable(
    given: Option<String>,
    current_dir: &Path,
) -> Result<PathBuf, &'static str> {
    let Some(path) = given else {
        return Err("agent-browser is not on PATH; install it or pass executable_path");
    };
    Ok(absolutize_against(PathBuf::from(path), current_dir))
}

/// Resolves an optional caller-supplied root against `current_dir`.
///
/// # Parameters
///
/// - `given`: the optional root text supplied by the caller.
/// - `current_dir`: the working directory captured at construction time.
///
/// # Returns
///
/// `Ok(None)` when no root was supplied, or the absolute root otherwise.
///
/// # Errors
///
/// Returns a configuration message when a supplied root is empty; an empty
/// root must not silently resolve to the working directory.
pub(crate) fn resolve_scratch_root(
    given: Option<String>,
    current_dir: &Path,
) -> Result<Option<PathBuf>, &'static str> {
    let Some(text) = given else {
        return Ok(None);
    };
    if text.is_empty() {
        return Err("the scratch root is empty");
    }
    Ok(Some(absolutize_against(PathBuf::from(text), current_dir)))
}

/// Returns `path` as an absolute path resolved against `current_dir`.
pub(crate) fn absolutize_against(path: PathBuf, current_dir: &Path) -> PathBuf {
    if path.is_absolute() {
        path
    } else {
        current_dir.join(path)
    }
}

#[cfg(test)]
mod tests {
    //! Tests for executable path resolution.

    use std::path::{Path, PathBuf};

    use super::{absolutize_against, resolve_executable, resolve_scratch_root};

    #[test]
    fn an_absolute_path_is_returned_unchanged() {
        let path = PathBuf::from("/tools/agent-browser");
        let resolved = absolutize_against(path.clone(), Path::new("/work"));
        assert_eq!(resolved, path, "an absolute path must not be rebased");
    }

    #[test]
    fn a_relative_path_is_resolved_against_the_supplied_directory() {
        let resolved = absolutize_against(PathBuf::from("bin/agent-browser"), Path::new("/work"));
        assert_eq!(
            resolved,
            PathBuf::from("/work/bin/agent-browser"),
            "a relative path resolves against the supplied working directory"
        );
    }

    #[test]
    fn a_supplied_scratch_root_is_resolved_against_the_construction_directory() {
        let resolved = resolve_scratch_root(Some("scratch".to_owned()), Path::new("/work"))
            .expect("a non-empty root should resolve");
        assert_eq!(
            resolved,
            Some(PathBuf::from("/work/scratch")),
            "a relative scratch root must be fixed at construction time"
        );
    }

    #[test]
    fn an_absolute_scratch_root_is_returned_unchanged() {
        let resolved = resolve_scratch_root(Some("/scratch".to_owned()), Path::new("/work"))
            .expect("an absolute root should resolve");
        assert_eq!(
            resolved,
            Some(PathBuf::from("/scratch")),
            "an absolute scratch root must not be rebased"
        );
    }

    #[test]
    fn an_absent_scratch_root_requests_a_generated_root() {
        let resolved =
            resolve_scratch_root(None, Path::new("/work")).expect("no supplied root is valid");
        assert_eq!(
            resolved, None,
            "no scratch root must leave ownership to the pool"
        );
    }

    #[test]
    fn an_empty_scratch_root_is_rejected_rather_than_using_the_working_directory() {
        let error = resolve_scratch_root(Some(String::new()), Path::new("/work"))
            .expect_err("an empty scratch root must not resolve to the working directory");
        assert!(
            error.contains("empty"),
            "the empty-root error must be named: {error}"
        );
    }

    #[test]
    fn a_missing_executable_reports_the_configuration_message() {
        let error = resolve_executable(None, Path::new("/work"))
            .expect_err("a missing executable must be a configuration error");
        assert!(
            error.contains("agent-browser is not on PATH"),
            "the missing executable message must be preserved: {error}"
        );
    }
}
