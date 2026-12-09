//! The oracle port backed by a short-lived Java child process.
//!
//! One process answers a whole batch. Its standard output and error go to
//! files, never pipes, so a full pipe cannot deadlock the child while the
//! parent waits; it writes its response to a file, flushes after every line,
//! and halts itself at its own deadline. The parent waits with a deadline,
//! kills and reaps on expiry, reads a bounded number of response bytes, and
//! hands the raw facts to the classifier. Identity is checked before launch
//! (class path and adapter digests) and after launch (the echoed header).

use std::{
    process::{Command, Stdio},
    time::Duration,
};

use camino::{Utf8Path, Utf8PathBuf};
use cap_std::{ambient_authority, fs::Dir};
use serde::{Deserialize, Serialize};
use wait_timeout::ChildExt;

use crate::{
    classify::{ExitKind, ProcessOutcome, classify, parse_response_header},
    domain::{Batch, BatchAnswers, BatchFailure, CaseId, Oracle, Query},
    manifest::{OraclePin, PROTOCOL_VERSION},
    pin,
    run_dir::RunDir,
};

const DEFAULT_DEADLINE: Duration = Duration::from_secs(60);
const DEFAULT_RESPONSE_LIMIT: usize = 4 * 1024 * 1024;
const ADAPTER_DEADLINE_MARGIN_SECS: u64 = 5;

/// Whether pin digests are verified before a launch.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PinPolicy {
    /// Verify jars, adapter sources, and the expected manifest digests.
    Enforced,
    /// Skip pin verification, for stub-launcher tests only.
    Skipped,
}

/// Where the Java program and the oracle build live.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct JavaInstallation {
    /// The Java program to run.
    pub(crate) java: Utf8PathBuf,
    /// The oracle build directory.
    pub(crate) build_dir: Utf8PathBuf,
}

#[derive(Deserialize)]
struct InstallationFile {
    java: String,
    build_dir: String,
}

impl JavaInstallation {
    /// Builds an installation value from explicit paths.
    #[must_use]
    pub(crate) fn new(java: Utf8PathBuf, build_dir: Utf8PathBuf) -> Self {
        Self { java, build_dir }
    }

    /// Reads `installation.json` from a build made by `make oracle-build`.
    pub(crate) fn from_build_dir(build_dir: &Utf8Path) -> Result<Self, BatchFailure> {
        let dir = Dir::open_ambient_dir(build_dir.as_std_path(), ambient_authority()).map_err(
            |error| {
                BatchFailure::OracleUnavailable(format!(
                    "cannot open oracle build directory {build_dir}: {error}; run `make \
                     oracle-build`"
                ))
            },
        )?;
        let text = dir.read_to_string("installation.json").map_err(|error| {
            BatchFailure::OracleUnavailable(format!(
                "cannot read {build_dir}/installation.json: {error}; run `make oracle-build`"
            ))
        })?;
        let parsed: InstallationFile = serde_json::from_str(&text).map_err(|error| {
            BatchFailure::OracleUnavailable(format!(
                "{build_dir}/installation.json is malformed: {error}"
            ))
        })?;
        Ok(Self::new(
            Utf8PathBuf::from(parsed.java),
            Utf8PathBuf::from(parsed.build_dir),
        ))
    }
}

/// An oracle backed by the Java adapter.
#[derive(Debug, Clone)]
pub(crate) struct JavaOracle {
    installation: JavaInstallation,
    repository_root: Utf8PathBuf,
    expectation: OraclePin,
    pin_policy: PinPolicy,
    deadline: Duration,
    response_limit: usize,
}

impl JavaOracle {
    /// Builds an adapter that enforces the supplied pin.
    #[must_use]
    pub(crate) fn new(
        installation: JavaInstallation,
        repository_root: Utf8PathBuf,
        expectation: OraclePin,
    ) -> Self {
        Self {
            installation,
            repository_root,
            expectation,
            pin_policy: PinPolicy::Enforced,
            deadline: DEFAULT_DEADLINE,
            response_limit: DEFAULT_RESPONSE_LIMIT,
        }
    }

    /// Builds an adapter from a build made by `make oracle-build`.
    pub(crate) fn from_build_dir(
        repository_root: &Utf8Path,
        build_dir: &Utf8Path,
        expectation: OraclePin,
    ) -> Result<Self, BatchFailure> {
        let installation = JavaInstallation::from_build_dir(build_dir)?;
        Ok(Self::new(
            installation,
            repository_root.to_owned(),
            expectation,
        ))
    }

    /// Overrides the parent deadline, for tests.
    #[must_use]
    pub(crate) const fn with_deadline(mut self, deadline: Duration) -> Self {
        self.deadline = deadline;
        self
    }

    /// Overrides the pin policy, for stub-launcher tests.
    #[must_use]
    pub(crate) const fn with_pin_policy(mut self, pin_policy: PinPolicy) -> Self {
        self.pin_policy = pin_policy;
        self
    }

    /// Overrides the response read limit, for stub-launcher tests.
    #[must_use]
    pub(crate) const fn with_response_limit(mut self, response_limit: usize) -> Self {
        self.response_limit = response_limit;
        self
    }

    fn check_pin(&self) -> Result<(), BatchFailure> {
        if self.pin_policy == PinPolicy::Skipped {
            return Ok(());
        }
        let digests = pin::compute(&self.repository_root, &self.installation.build_dir)?;
        if digests.classpath != self.expectation.classpath_sha256 {
            return Err(BatchFailure::PinMismatch(format!(
                "class path digest is {}, the manifest records {}",
                digests.classpath, self.expectation.classpath_sha256
            )));
        }
        if digests.adapter != self.expectation.adapter_sha256 {
            return Err(BatchFailure::PinMismatch(format!(
                "adapter digest is {}, the manifest records {}",
                digests.adapter, self.expectation.adapter_sha256
            )));
        }
        if digests.checksums != self.expectation.sha256sums_sha256 {
            return Err(BatchFailure::PinMismatch(format!(
                "checksum list digest is {}, the manifest records {}",
                digests.checksums, self.expectation.sha256sums_sha256
            )));
        }
        Ok(())
    }

    fn launch(&self, run: &RunDir, batch: &Batch) -> Result<ProcessOutcome, BatchFailure> {
        let request = request_document(batch, self.deadline);
        let request_bytes =
            serde_json::to_vec(&request).map_err(|error| BatchFailure::OracleCrash {
                in_progress: None,
                detail: format!("cannot serialize the request: {error}"),
            })?;
        run.write("request.json", &request_bytes)?;
        let stdout = run.create_stdio("stdout.log")?;
        let stderr = run.create_stdio("stderr.log")?;
        let class_path = format!(
            "{}/*:{}",
            self.installation.build_dir.join("lib"),
            self.installation.build_dir.join("classes")
        );
        let mut command = Command::new(self.installation.java.as_std_path());
        command
            .arg(format!("-Duser.home={}", run.path.join("home")))
            .arg("-Djava.awt.headless=true")
            .arg("-Duser.language=en")
            .arg("-Duser.country=GB")
            .arg("-Duser.timezone=UTC")
            .arg("-Dfile.encoding=UTF-8")
            .arg("-Dgalen.range.approximation=2")
            .arg("-Dgalen.spec.global.visibility=true")
            .arg("-cp")
            .arg(class_path)
            .arg("gallus.oracle.Main")
            .arg(run.path.join("request.json"))
            .arg(run.path.join("response.jsonl"))
            .current_dir(run.path.as_std_path())
            .env_clear()
            .stdin(Stdio::null())
            .stdout(stdout)
            .stderr(stderr);
        let mut child = command.spawn().map_err(|error| {
            BatchFailure::OracleUnavailable(format!(
                "cannot start {}: {error}",
                self.installation.java
            ))
        })?;
        let (status, is_deadline_exceeded) = match child.wait_timeout(self.deadline) {
            Ok(Some(status)) => (exit_kind(status), false),
            Ok(None) => {
                drop(child.kill());
                drop(child.wait());
                (ExitKind::Signalled, true)
            }
            Err(error) => {
                drop(child.kill());
                drop(child.wait());
                return Err(BatchFailure::OracleCrash {
                    in_progress: None,
                    detail: format!("cannot wait for the child: {error}"),
                });
            }
        };
        let (response, is_response_truncated) = run.read_response(self.response_limit)?;
        let stderr_tail = run.read_stderr_tail()?;
        Ok(ProcessOutcome {
            status,
            response,
            stderr_tail,
            is_deadline_exceeded,
            is_response_truncated,
        })
    }
}

fn exit_kind(status: std::process::ExitStatus) -> ExitKind {
    status.code().map_or(ExitKind::Signalled, ExitKind::Exited)
}

impl JavaOracle {
    /// Answers a batch and returns the response header when it was well formed.
    pub(crate) fn answer_with_header(
        &self,
        batch: &Batch,
    ) -> Result<(BatchAnswers, Option<crate::classify::Header>), BatchFailure> {
        self.check_pin()?;
        let run = RunDir::create(&self.installation.build_dir)?;
        let outcome = self.launch(&run, batch)?;
        let answers = classify(&outcome, batch)?;
        let header = std::str::from_utf8(&outcome.response)
            .ok()
            .and_then(|text| parse_response_header(text).ok());
        if let Some(parsed_header) = &header {
            self.expectation.check_header(parsed_header)?;
        }
        if !answers.has_failures() {
            run.remove();
        }
        Ok((answers, header))
    }
}

impl Oracle for JavaOracle {
    fn answer(&self, batch: &Batch) -> Result<BatchAnswers, BatchFailure> {
        self.answer_with_header(batch)
            .map(|(answers, _header)| answers)
    }
}

#[derive(Serialize)]
struct RequestDocument<'a> {
    protocol: &'a str,
    #[serde(rename = "deadlineMillis")]
    deadline_millis: u64,
    queries: Vec<RequestQuery<'a>>,
}

#[derive(Serialize)]
struct RequestQuery<'a> {
    id: &'a CaseId,
    query: &'a Query,
}

fn request_document(batch: &Batch, deadline: Duration) -> RequestDocument<'_> {
    let adapter_deadline = deadline
        .saturating_sub(Duration::from_secs(ADAPTER_DEADLINE_MARGIN_SECS))
        .as_millis()
        .max(1);
    RequestDocument {
        protocol: PROTOCOL_VERSION,
        deadline_millis: u64::try_from(adapter_deadline).unwrap_or(u64::MAX),
        queries: batch
            .entries()
            .iter()
            .map(|entry| RequestQuery {
                id: &entry.id,
                query: &entry.query,
            })
            .collect(),
    }
}
