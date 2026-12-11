//! The fresh per-run directory used by the Java subprocess adapter.
//!
//! Every run gets its own directory containing the request, the response, the
//! child's standard output and error, an empty home directory, and a
//! defensive `galen.config`. The directory is removed after a successful run
//! and kept after a failure for diagnosis.

use std::{
    io::{Read as _, Seek as _},
    process::Stdio,
    sync::atomic::{AtomicU64, Ordering},
};

use camino::{Utf8Path, Utf8PathBuf};
use cap_std::{ambient_authority, fs::Dir};

use crate::domain::BatchFailure;

const STDERR_WINDOW: usize = 64 * 1024;
static NEXT_RUN: AtomicU64 = AtomicU64::new(0);

pub(crate) struct RunDir {
    build: Dir,
    dir: Dir,
    name: String,
    pub(crate) path: Utf8PathBuf,
}

impl RunDir {
    pub(crate) fn create(build_dir: &Utf8Path) -> Result<Self, BatchFailure> {
        let build = Dir::open_ambient_dir(build_dir.as_std_path(), ambient_authority()).map_err(
            |error| {
                BatchFailure::OracleUnavailable(format!(
                    "cannot open oracle build directory {build_dir}: {error}; run `make \
                     oracle-build`"
                ))
            },
        )?;
        build
            .create_dir_all("run")
            .map_err(|error| BatchFailure::OracleCrash {
                in_progress: None,
                detail: format!("cannot create the run root: {error}"),
            })?;
        let serial = NEXT_RUN.fetch_add(1, Ordering::Relaxed);
        let name = format!("run-{}-{serial}", std::process::id());
        build
            .create_dir_all(&name)
            .map_err(|error| BatchFailure::OracleCrash {
                in_progress: None,
                detail: format!("cannot create run directory {name}: {error}"),
            })?;
        let dir = build
            .open_dir(&name)
            .map_err(|error| BatchFailure::OracleCrash {
                in_progress: None,
                detail: format!("cannot open run directory {name}: {error}"),
            })?;
        dir.create_dir_all("home")
            .map_err(|error| BatchFailure::OracleCrash {
                in_progress: None,
                detail: format!("cannot create the empty home directory: {error}"),
            })?;
        dir.write(
            "galen.config",
            "galen.range.approximation=2\ngalen.spec.global.visibility=true\n",
        )
        .map_err(|error| BatchFailure::OracleCrash {
            in_progress: None,
            detail: format!("cannot write galen.config: {error}"),
        })?;
        Ok(Self {
            build,
            dir,
            path: build_dir.join(&name),
            name,
        })
    }

    pub(crate) fn write(&self, name: &str, contents: &[u8]) -> Result<(), BatchFailure> {
        self.dir
            .write(name, contents)
            .map_err(|error| BatchFailure::OracleCrash {
                in_progress: None,
                detail: format!("cannot write {name}: {error}"),
            })
    }

    pub(crate) fn create_stdio(&self, name: &str) -> Result<std::process::Stdio, BatchFailure> {
        self.dir
            .create(name)
            .map(|file| Stdio::from(file.into_std()))
            .map_err(|error| BatchFailure::OracleCrash {
                in_progress: None,
                detail: format!("cannot create {name}: {error}"),
            })
    }

    pub(crate) fn read_response(&self, limit: usize) -> Result<(Vec<u8>, bool), BatchFailure> {
        let Ok(file) = self.dir.open("response.jsonl") else {
            return Ok((Vec::new(), false));
        };
        let mut limited = file.take(u64::try_from(limit).unwrap_or(u64::MAX).saturating_add(1));
        let mut bytes = Vec::new();
        limited
            .read_to_end(&mut bytes)
            .map_err(|error| BatchFailure::OracleCrash {
                in_progress: None,
                detail: format!("cannot read the response: {error}"),
            })?;
        if bytes.len() > limit {
            bytes.truncate(limit);
            return Ok((bytes, true));
        }
        Ok((bytes, false))
    }

    pub(crate) fn read_stderr_tail(&self) -> Result<String, BatchFailure> {
        let Ok(mut file) = self.dir.open("stderr.log") else {
            return Ok(String::new());
        };
        let length = file
            .metadata()
            .map_err(|error| BatchFailure::OracleCrash {
                in_progress: None,
                detail: format!("cannot stat standard error: {error}"),
            })?
            .len();
        let window = u64::try_from(STDERR_WINDOW).unwrap_or(u64::MAX);
        let start = length.saturating_sub(window);
        file.seek(std::io::SeekFrom::Start(start))
            .map_err(|error| BatchFailure::OracleCrash {
                in_progress: None,
                detail: format!("cannot seek standard error: {error}"),
            })?;
        let mut limited = file.take(window);
        let mut bytes = Vec::new();
        limited
            .read_to_end(&mut bytes)
            .map_err(|error| BatchFailure::OracleCrash {
                in_progress: None,
                detail: format!("cannot read standard error: {error}"),
            })?;
        Ok(String::from_utf8_lossy(&bytes).into_owned())
    }

    pub(crate) fn remove(self) { drop(self.build.remove_dir_all(&self.name)); }
}
