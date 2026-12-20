//! Executable and working-directory resolution for the Python pool.
//!
//! Callers may pass relative executable, Chrome or scratch paths. Each case
//! runs with its temporary directory as the subprocess working directory, so
//! this module resolves paths against the process working directory at
//! construction time instead of letting them resolve beneath a case directory.
//! The working directory is read only when a supplied path is relative, so
//! absolute configuration still constructs a pool when the working directory
//! has been removed.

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

/// The absolute paths resolved for one pool.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct PoolPaths {
    /// The resolved browser automation executable.
    pub(crate) executable: PathBuf,
    /// The resolved browser binary, when one was supplied.
    pub(crate) chrome: Option<PathBuf>,
    /// The resolved scratch root, when the caller supplied one.
    pub(crate) scratch_root: Option<PathBuf>,
}

/// Resolves the pool's supplied paths, consulting `current_dir` only when a
/// relative path needs it.
///
/// # Errors
///
/// Returns a configuration message when no executable was supplied or
/// discovered, a supplied scratch root is empty, or a relative path needs a
/// working directory that cannot be resolved.
pub(crate) fn resolve_pool_paths(
    executable_path: Option<String>,
    chrome_path: Option<String>,
    scratch_root_path: Option<String>,
    lookup_current_dir: impl FnOnce() -> Result<PathBuf, String>,
) -> Result<PoolPaths, String> {
    let executable = executable_path
        .ok_or_else(|| {
            "agent-browser is not on PATH; install it or pass executable_path".to_owned()
        })
        .map(PathBuf::from)?;
    let scratch_root = validated_scratch_root(scratch_root_path)?;
    let chrome = chrome_path.map(PathBuf::from);
    let needs_current_dir = executable.is_relative()
        || chrome.as_deref().is_some_and(Path::is_relative)
        || scratch_root.as_deref().is_some_and(Path::is_relative);
    let current_dir = needs_current_dir
        .then(|| {
            lookup_current_dir()
                .map_err(|error| format!("cannot resolve the working directory: {error}"))
        })
        .transpose()?;
    Ok(PoolPaths {
        executable: absolutize(executable, current_dir.as_deref()),
        chrome: chrome.map(|path| absolutize(path, current_dir.as_deref())),
        scratch_root: scratch_root.map(|path| absolutize(path, current_dir.as_deref())),
    })
}

fn validated_scratch_root(scratch_root_path: Option<String>) -> Result<Option<PathBuf>, String> {
    let Some(text) = scratch_root_path else {
        return Ok(None);
    };
    if text.is_empty() {
        return Err("the scratch root is empty".to_owned());
    }
    Ok(Some(PathBuf::from(text)))
}

fn absolutize(path: PathBuf, current_dir: Option<&Path>) -> PathBuf {
    match current_dir {
        Some(directory) if path.is_relative() => directory.join(path),
        _ => path,
    }
}

#[cfg(test)]
mod tests {
    //! Tests for lazy executable, Chrome and scratch-root path resolution.

    use std::path::PathBuf;

    use super::resolve_pool_paths;

    #[test]
    fn absolute_paths_do_not_consult_the_working_directory() {
        let resolved = resolve_pool_paths(
            Some("/tools/agent-browser".to_owned()),
            Some("/browsers/chrome".to_owned()),
            Some("/scratch".to_owned()),
            || Err("the working directory is gone".to_owned()),
        )
        .expect("absolute paths must not require the working directory");
        assert_eq!(
            resolved.executable,
            PathBuf::from("/tools/agent-browser"),
            "the absolute executable must be retained"
        );
        assert_eq!(
            resolved.chrome,
            Some(PathBuf::from("/browsers/chrome")),
            "the absolute Chrome path must be retained"
        );
        assert_eq!(
            resolved.scratch_root,
            Some(PathBuf::from("/scratch")),
            "the absolute scratch root must be retained"
        );
    }

    #[test]
    fn absolute_executable_and_absent_scratch_root_need_no_working_directory() {
        let resolved =
            resolve_pool_paths(Some("/tools/agent-browser".to_owned()), None, None, || {
                Err("the working directory is gone".to_owned())
            })
            .expect("an absolute executable and generated scratch root need no working directory");
        assert_eq!(
            resolved.scratch_root, None,
            "an absent scratch root must remain absent"
        );
        assert_eq!(
            resolved.chrome, None,
            "an absent Chrome path must remain absent"
        );
    }

    #[test]
    fn relative_paths_resolve_against_the_supplied_working_directory() {
        let resolved = resolve_pool_paths(
            Some("bin/agent-browser".to_owned()),
            Some("chrome".to_owned()),
            Some("scratch".to_owned()),
            || Ok(PathBuf::from("/work")),
        )
        .expect("relative paths should resolve against the captured directory");
        assert_eq!(
            resolved.executable,
            PathBuf::from("/work/bin/agent-browser"),
            "a relative executable must resolve against the construction directory"
        );
        assert_eq!(
            resolved.chrome,
            Some(PathBuf::from("/work/chrome")),
            "a relative Chrome path must resolve against the construction directory"
        );
        assert_eq!(
            resolved.scratch_root,
            Some(PathBuf::from("/work/scratch")),
            "a relative scratch root must resolve against the construction directory"
        );
    }

    #[test]
    fn a_relative_path_reports_a_missing_working_directory() {
        let error = resolve_pool_paths(
            Some("/tools/agent-browser".to_owned()),
            Some("chrome".to_owned()),
            Some("/scratch".to_owned()),
            || Err("the working directory is gone".to_owned()),
        )
        .expect_err("a relative Chrome path must require the working directory");
        assert!(
            error.contains("cannot resolve the working directory"),
            "the working-directory error must be named: {error}"
        );
        assert!(
            error.contains("the working directory is gone"),
            "the lookup failure must be preserved: {error}"
        );
    }

    #[test]
    fn an_empty_scratch_root_is_rejected_without_the_working_directory() {
        let error = resolve_pool_paths(
            Some("/tools/agent-browser".to_owned()),
            None,
            Some(String::new()),
            || Err("the working directory is gone".to_owned()),
        )
        .expect_err("an empty scratch root must be rejected before any lookup");
        assert!(
            error.contains("empty"),
            "the empty-root error must be named: {error}"
        );
    }

    #[test]
    fn a_missing_executable_reports_the_configuration_message() {
        let error = resolve_pool_paths(None, None, None, || {
            Err("the working directory is gone".to_owned())
        })
        .expect_err("a missing executable must be a configuration error");
        assert!(
            error.contains("agent-browser is not on PATH"),
            "the missing executable message must be preserved: {error}"
        );
    }
}
