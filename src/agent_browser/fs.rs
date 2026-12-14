//! Filesystem removal behind a narrow adapter seam.
//!
//! Directory creation remains in the lease and Python constructors, whose roots
//! are injected through configuration. Removal is isolated here so cleanup
//! failures and lease rollback can be exercised without relying on host
//! permissions.

use std::path::Path;

use cap_std::{ambient_authority, fs::Dir};

use super::{AgentBrowserAdapter, Lease};
use crate::case::MeasurementFailure;

pub(crate) trait DirectoryOps: Send + Sync {
    fn remove(&self, root: &Path, name: &str) -> Result<(), String>;
}

pub(crate) struct SystemDirectoryOps;

impl DirectoryOps for SystemDirectoryOps {
    fn remove(&self, root: &Path, name: &str) -> Result<(), String> {
        Dir::open_ambient_dir(root, ambient_authority())
            .and_then(|directory| directory.remove_dir_all(name))
            .map_err(|error| error.to_string())
    }
}

impl AgentBrowserAdapter {
    pub(super) fn remove_case(&self, lease: &Lease) -> Option<MeasurementFailure> {
        self.support
            .directories
            .remove(&self.config.scratch_root, &lease.name)
            .err()
            .map(|error| {
                MeasurementFailure::Cleanup(format!(
                    "cannot remove {}: {error}",
                    lease.base.display()
                ))
            })
    }

    pub(super) fn remove_browser(&self, lease: &Lease) -> Option<MeasurementFailure> {
        self.support
            .directories
            .remove(&self.config.browser_root, &lease.name)
            .err()
            .map(|error| {
                MeasurementFailure::Cleanup(format!(
                    "cannot remove {}: {error}",
                    lease.browser.display()
                ))
            })
    }

    pub(super) fn remove_runtime(&self, lease: &Lease) -> Option<MeasurementFailure> {
        self.support
            .directories
            .remove(&self.config.runtime_root, &lease.runtime_name)
            .err()
            .map(|error| {
                MeasurementFailure::Cleanup(format!(
                    "cannot remove {}: {error}",
                    lease.runtime.display()
                ))
            })
    }
}
