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

    use super::{absolutize_against, resolve_executable};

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
    fn a_missing_executable_reports_the_configuration_message() {
        let error = resolve_executable(None, Path::new("/work"))
            .expect_err("a missing executable must be a configuration error");
        assert!(
            error.contains("agent-browser is not on PATH"),
            "the missing executable message must be preserved: {error}"
        );
    }
}
