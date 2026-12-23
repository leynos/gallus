//! Tests for pool path resolution, close gating and scratch-root ownership.

use std::{
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
};

use pyo3::Python;

use super::{BrowserViewPool, SuppliedPaths, lock_state};
use crate::{clock::SystemClock, scratch::ScratchEnvironment};

/// An environment whose working directory no longer exists.
struct MissingWorkingDirectory {
    current_dir_called: AtomicBool,
}

impl MissingWorkingDirectory {
    fn new() -> Self {
        Self {
            current_dir_called: AtomicBool::new(false),
        }
    }

    fn current_dir_called(&self) -> bool { self.current_dir_called.load(Ordering::Relaxed) }
}

impl ScratchEnvironment for MissingWorkingDirectory {
    fn current_dir(&self) -> Result<PathBuf, String> {
        self.current_dir_called.store(true, Ordering::Relaxed);
        Err("the working directory is gone".to_owned())
    }

    fn temp_dir(&self) -> PathBuf { PathBuf::from("/tmp") }

    fn process_id(&self) -> u32 { 4242 }

    fn claim_root(&self, _root: &Path) -> Result<(), String> { Ok(()) }

    fn create_root(&self, _root: &Path) -> Result<(), String> { Ok(()) }

    fn remove_root(&self, _root: &Path) -> Result<(), String> { Ok(()) }
}

/// A scratch environment that records root removals.
struct RecordingEnvironment {
    removed: AtomicUsize,
}

impl RecordingEnvironment {
    fn new() -> Self {
        Self {
            removed: AtomicUsize::new(0),
        }
    }

    fn remove_calls(&self) -> usize { self.removed.load(Ordering::Relaxed) }
}

impl ScratchEnvironment for RecordingEnvironment {
    fn current_dir(&self) -> Result<PathBuf, String> { Ok(PathBuf::from("/work")) }

    fn temp_dir(&self) -> PathBuf { PathBuf::from("/tmp") }

    fn process_id(&self) -> u32 { 4242 }

    fn claim_root(&self, _root: &Path) -> Result<(), String> { Ok(()) }

    fn create_root(&self, _root: &Path) -> Result<(), String> { Ok(()) }

    fn remove_root(&self, _root: &Path) -> Result<(), String> {
        self.removed.fetch_add(1, Ordering::Relaxed);
        Ok(())
    }
}

fn recording_pool() -> (BrowserViewPool, Arc<RecordingEnvironment>) {
    let environment = Arc::new(RecordingEnvironment::new());
    let pool = BrowserViewPool::construct(
        environment.clone(),
        Arc::new(SystemClock),
        SuppliedPaths {
            executable: Some("/tools/agent-browser".to_owned()),
            chrome: Some("/browsers/chrome".to_owned()),
            scratch_root: None,
        },
    )
    .expect("an absolute executable should construct a pool");
    (pool, environment)
}

#[test]
fn absolute_paths_construct_a_pool_without_the_working_directory() {
    let environment = Arc::new(MissingWorkingDirectory::new());
    let pool = BrowserViewPool::construct(
        environment.clone(),
        Arc::new(SystemClock),
        SuppliedPaths {
            executable: Some("/tools/agent-browser".to_owned()),
            chrome: Some("/browsers/chrome".to_owned()),
            scratch_root: Some("/scratch/pool".to_owned()),
        },
    )
    .expect("absolute paths must not require the working directory");
    assert_eq!(
        pool.scratch_root(),
        "/scratch/pool",
        "the absolute scratch root must be retained"
    );
    assert!(
        !environment.current_dir_called(),
        "absolute paths must not consult the working directory"
    );
}

#[test]
fn a_relative_path_reports_a_missing_working_directory() {
    let environment = Arc::new(MissingWorkingDirectory::new());
    let Err(error) = BrowserViewPool::construct(
        environment.clone(),
        Arc::new(SystemClock),
        SuppliedPaths {
            executable: Some("bin/agent-browser".to_owned()),
            chrome: None,
            scratch_root: None,
        },
    ) else {
        panic!("a relative executable must need the working directory");
    };
    assert!(
        error.contains("cannot resolve the working directory"),
        "the missing working directory must be reported: {error}"
    );
    assert!(
        environment.current_dir_called(),
        "a relative path must consult the working directory"
    );
}

#[test]
fn unverified_cleanup_retains_the_scratch_root_and_repeats_the_error() {
    let (mut pool, environment) = recording_pool();
    let first = pool.finish_close(Some("survivor scan failed".to_owned()));
    assert!(
        first
            .as_ref()
            .is_err_and(|error| error.contains("browser cleanup was not verified")),
        "an unverified cleanup must fail close: {first:?}"
    );
    assert_eq!(
        environment.remove_calls(),
        0,
        "close must not remove the scratch root after unverified cleanup"
    );
    let repeated = pool.finish_close(None);
    assert!(
        repeated
            .as_ref()
            .is_err_and(|error| error.contains("browser cleanup was not verified")),
        "a repeated close must keep reporting the unverified cleanup: {repeated:?}"
    );
    assert_eq!(
        environment.remove_calls(),
        0,
        "a repeated close must still retain the scratch root"
    );
}

#[test]
fn verified_close_removes_the_scratch_root() {
    let (mut pool, environment) = recording_pool();
    let first = pool.finish_close(None);
    assert!(
        first.is_ok(),
        "a verified close must remove the scratch root: {first:?}"
    );
    assert_eq!(
        environment.remove_calls(),
        1,
        "a verified close must remove the owned scratch root once"
    );
    let repeated = pool.finish_close(None);
    assert!(
        repeated.is_ok(),
        "a repeated verified close must be a no-op: {repeated:?}"
    );
    assert_eq!(
        environment.remove_calls(),
        1,
        "the removed root must not be removed twice"
    );
}

#[test]
fn python_close_retains_the_scratch_root_after_unverified_cleanup() {
    Python::initialize();
    let (mut pool, environment) = recording_pool();
    lock_state(&pool.state).record_unverified_cleanup("survivor scan failed".to_owned());
    let first = Python::attach(|py| pool.close(py));
    let Err(first) = first else {
        panic!("close must reject a retained unverified cleanup");
    };
    let message = first.to_string();
    assert!(
        message.contains("browser cleanup was not verified"),
        "close must report the unverified cleanup: {message}"
    );
    assert_eq!(
        environment.remove_calls(),
        0,
        "Python close must retain the scratch root after unverified cleanup"
    );
    let repeated = Python::attach(|py| pool.close(py));
    assert!(
        repeated.is_err(),
        "a repeated Python close must keep reporting the unverified cleanup"
    );
    assert_eq!(
        environment.remove_calls(),
        0,
        "a repeated Python close must not remove the retained root"
    );
}
