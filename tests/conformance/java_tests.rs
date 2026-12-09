//! Stub-launcher and pin tests for the subprocess adapter.
//!
//! These tests exercise the real `std::process` path without Java: a shell
//! script stands in for the Java program and receives the same request and
//! response paths. They run in the ordinary tier on Unix hosts.

use std::time::Duration;

use camino::{Utf8Path, Utf8PathBuf};
use cap_std::{
    ambient_authority,
    fs::{Dir, Permissions, PermissionsExt},
};
use tempfile::TempDir;

use crate::{
    domain::{
        Batch,
        BatchEntry,
        BatchFailure,
        CaseFailure,
        CaseId,
        CaseOutcome,
        Oracle,
        Query,
        SyntaxMode,
        SyntaxQuery,
    },
    java::{JavaInstallation, JavaOracle, PinPolicy},
    manifest::OraclePin,
    pin::{self, PinDigests},
    test_support::required_context,
};

fn utf8(path: &std::path::Path) -> Utf8PathBuf {
    required_context(
        Utf8PathBuf::try_from(path.to_path_buf()),
        "temporary paths should be UTF-8",
    )
}

struct Stub {
    _temp: TempDir,
    root: Utf8PathBuf,
    java: Utf8PathBuf,
    build: Utf8PathBuf,
}

fn stub(body: &str) -> Stub {
    let temp = required_context(TempDir::new(), "cannot create temp dir");
    let root = utf8(temp.path());
    let java = root.join("launcher.sh");
    let script = format!(
        "#!/bin/sh\nset -eu\nlast=\"\"\nfor arg in \"$@\"; do last=\"$arg\"; done\n{body}\n"
    );
    let root_dir = required_context(
        Dir::open_ambient_dir(&root, ambient_authority()),
        "cannot open the stub root",
    );
    required_context(
        root_dir.write("launcher.sh", script),
        "cannot write the stub launcher",
    );
    required_context(
        root_dir.set_permissions("launcher.sh", Permissions::from_mode(0o755)),
        "cannot make the stub executable",
    );
    let build = root.join("oracle");
    required_context(
        Dir::create_ambient_dir_all(&build, ambient_authority()),
        "cannot create the oracle directory",
    );
    Stub {
        _temp: temp,
        root,
        java,
        build,
    }
}

fn batch() -> Batch {
    required_context(
        Batch::new(vec![BatchEntry {
            id: CaseId::new("case"),
            query: Query::Syntax(SyntaxQuery {
                mode: SyntaxMode::Line,
                source: "width 240 to 720 px".to_owned(),
            }),
        }]),
        "the batch should have one unique case",
    )
}

fn oracle(stub: &Stub, deadline: Duration) -> JavaOracle {
    let installation = JavaInstallation::new(stub.java.clone(), stub.build.clone());
    JavaOracle::new(
        installation,
        stub.root.clone(),
        OraclePin::enforced(
            "unused".to_owned(),
            "unused".to_owned(),
            "unused".to_owned(),
        ),
    )
    .with_pin_policy(PinPolicy::Skipped)
    .with_deadline(deadline)
}

fn open_dir(path: &Utf8Path, context: &str) -> Dir {
    required_context(Dir::open_ambient_dir(path, ambient_authority()), context)
}

fn create_dir(path: &Utf8Path, context: &str) {
    required_context(
        Dir::create_ambient_dir_all(path, ambient_authority()),
        context,
    );
}

#[test]
fn a_sleeping_child_times_out_and_is_reaped() {
    let temp = required_context(TempDir::new(), "cannot create temp dir");
    let root = utf8(temp.path());
    let pid_file = root.join("child.pid");
    let sleeping = stub(&format!("echo $$ > \"{pid_file}\"\nexec /bin/sleep 30"));
    let result = oracle(&sleeping, Duration::from_secs(2)).answer(&batch());
    assert_eq!(
        result,
        Err(BatchFailure::OracleTimeout),
        "the parent deadline must produce oracle_timeout"
    );
    #[cfg(target_os = "linux")]
    {
        let root_dir = open_dir(&root, "cannot open the pid directory");
        let pid_text = required_context(
            root_dir.read_to_string("child.pid"),
            "the stub should have recorded its pid",
        );
        let pid = required_context(pid_text.trim().parse::<u32>(), "the pid should be numeric");
        let proc_dir = open_dir(Utf8Path::new("/proc"), "cannot open /proc");
        assert!(
            !proc_dir.exists(pid.to_string()),
            "the timed-out child should have been killed and reaped"
        );
    }
}

#[test]
fn a_non_zero_exit_is_a_crash() {
    let crashing = stub("exit 3");
    let result = oracle(&crashing, Duration::from_secs(10)).answer(&batch());
    assert!(
        matches!(result, Err(BatchFailure::OracleCrash { .. })),
        "a non-zero exit must be oracle_crash, got {result:?}"
    );
}

#[test]
fn an_oversized_response_is_a_protocol_violation() {
    let oversized = stub("/usr/bin/yes x | /usr/bin/head -c 100000 > \"$last\"");
    let result = required_context(
        oracle(&oversized, Duration::from_secs(10))
            .with_response_limit(128)
            .answer(&batch()),
        "an oversized response is a case failure",
    );
    for (_, outcome) in result.iter() {
        assert!(
            matches!(
                outcome,
                CaseOutcome::Failed(CaseFailure::ProtocolViolation { .. })
            ),
            "an oversized response must never become an answer"
        );
    }
}

#[test]
fn a_missing_java_program_is_unavailable() {
    let temp = required_context(TempDir::new(), "cannot create temp dir");
    let root = utf8(temp.path());
    let build = root.join("oracle");
    create_dir(&build, "cannot create the oracle directory");
    let installation = JavaInstallation::new(root.join("no-such-java"), build);
    let result = JavaOracle::new(
        installation,
        root,
        OraclePin::enforced(
            "unused".to_owned(),
            "unused".to_owned(),
            "unused".to_owned(),
        ),
    )
    .with_pin_policy(PinPolicy::Skipped)
    .answer(&batch());
    assert!(
        matches!(result, Err(BatchFailure::OracleUnavailable(_))),
        "a missing Java program must be oracle_unavailable, got {result:?}"
    );
}

#[test]
fn an_empty_oracle_directory_is_unavailable() {
    let temp = required_context(TempDir::new(), "cannot create temp dir");
    let empty = utf8(temp.path()).join("empty-oracle");
    create_dir(&empty, "cannot create the empty directory");
    let result = JavaInstallation::from_build_dir(&empty);
    assert!(
        matches!(result, Err(BatchFailure::OracleUnavailable(_))),
        "an empty oracle directory must be oracle_unavailable, got {result:?}"
    );
}

struct PinFixture {
    _temp: TempDir,
    repository: Utf8PathBuf,
    build: Utf8PathBuf,
    digests: PinDigests,
}

fn pin_fixture() -> PinFixture {
    let temp = required_context(TempDir::new(), "cannot create temp dir");
    let root = utf8(temp.path());
    let repository = root.join("repo");
    let build = root.join("oracle");
    let source_dir = repository.join("tools/galen-oracle/src/main/java/gallus/oracle");
    create_dir(&source_dir, "cannot create the source tree");
    create_dir(&build.join("lib"), "cannot create the oracle lib");
    create_dir(&build.join("classes"), "cannot create the oracle classes");
    let repo_dir = open_dir(&repository, "cannot open the repository fixture");
    required_context(
        repo_dir.write(
            "tools/galen-oracle/src/main/java/gallus/oracle/Main.java",
            "final class Main {}\n",
        ),
        "cannot write the adapter source",
    );
    required_context(
        repo_dir.write("tools/galen-oracle/pom.xml", "<project/>\n"),
        "cannot write the adapter pom",
    );
    let jar = b"first jar";
    let build_dir = open_dir(&build, "cannot open the oracle fixture");
    required_context(
        build_dir.write("lib/first.jar", jar),
        "cannot write the first jar",
    );
    required_context(
        repo_dir.write(
            "tools/galen-oracle/SHA256SUMS",
            format!("{}  first.jar\n", crate::manifest::sha256_hex(jar)),
        ),
        "cannot write the checksum file",
    );
    let digests = required_context(
        pin::compute(&repository, &build),
        "the pin fixture should verify",
    );
    PinFixture {
        _temp: temp,
        repository,
        build,
        digests,
    }
}

#[test]
fn appending_a_byte_to_a_jar_is_a_pin_mismatch() {
    let fixture = pin_fixture();
    let build_dir = open_dir(&fixture.build, "cannot open the oracle fixture");
    let mut bytes = required_context(
        build_dir.read("lib/first.jar"),
        "cannot read the jar fixture",
    );
    bytes.push(b'!');
    required_context(
        build_dir.write("lib/first.jar", &bytes),
        "cannot rewrite the jar",
    );
    let result = pin::compute(&fixture.repository, &fixture.build);
    assert!(
        matches!(result, Err(BatchFailure::PinMismatch(_))),
        "a changed jar must be a pin mismatch, got {result:?}"
    );
}

#[test]
fn adding_an_extra_jar_is_a_pin_mismatch() {
    let fixture = pin_fixture();
    let build_dir = open_dir(&fixture.build, "cannot open the oracle fixture");
    required_context(
        build_dir.write("lib/extra.jar", b"extra"),
        "cannot add the extra jar",
    );
    let result = pin::compute(&fixture.repository, &fixture.build);
    assert!(
        matches!(result, Err(BatchFailure::PinMismatch(_))),
        "an extra jar must be a pin mismatch, got {result:?}"
    );
}

fn mismatch_expectation(fixture: &PinFixture) -> OraclePin {
    OraclePin::enforced(
        "0000000000000000000000000000000000000000000000000000000000000000".to_owned(),
        fixture.digests.adapter.clone(),
        fixture.digests.checksums.clone(),
    )
}

#[test]
fn an_expected_digest_mismatch_is_a_pin_mismatch() {
    let fixture = pin_fixture();
    let mismatch_installation = JavaInstallation::new(
        Utf8Path::new("/usr/bin/java").to_owned(),
        fixture.build.clone(),
    );
    let result = JavaOracle::new(
        mismatch_installation,
        fixture.repository.clone(),
        mismatch_expectation(&fixture),
    )
    .answer(&batch());
    assert!(
        matches!(result, Err(BatchFailure::PinMismatch(_))),
        "a manifest digest mismatch must be a pin mismatch, got {result:?}"
    );
}

fn failure_variant(result: &Result<crate::domain::BatchAnswers, BatchFailure>) -> &'static str {
    match result {
        Err(BatchFailure::OracleUnavailable(_)) => "oracle_unavailable",
        Err(BatchFailure::OracleTimeout) => "oracle_timeout",
        Err(BatchFailure::OracleCrash { .. }) => "oracle_crash",
        Err(BatchFailure::PinMismatch(_)) => "pin_mismatch",
        Ok(_) => "answers",
    }
}

#[test]
fn every_launch_failure_variant_is_reachable() {
    let mut observed = std::collections::BTreeSet::new();

    let missing = required_context(TempDir::new(), "cannot create temp dir");
    let missing_root = utf8(missing.path());
    let missing_build = missing_root.join("oracle");
    create_dir(&missing_build, "cannot create the oracle directory");
    let installation = JavaInstallation::new(missing_root.join("no-such-java"), missing_build);
    let unavailable = JavaOracle::new(
        installation,
        missing_root,
        OraclePin::enforced(
            "unused".to_owned(),
            "unused".to_owned(),
            "unused".to_owned(),
        ),
    )
    .with_pin_policy(PinPolicy::Skipped)
    .answer(&batch());
    observed.insert(failure_variant(&unavailable));

    let crashing = stub("exit 3");
    let crash = oracle(&crashing, Duration::from_secs(10)).answer(&batch());
    observed.insert(failure_variant(&crash));

    let sleeping = stub("exec /bin/sleep 30");
    let timeout = oracle(&sleeping, Duration::from_secs(2)).answer(&batch());
    observed.insert(failure_variant(&timeout));

    let fixture = pin_fixture();
    let mismatch_installation = JavaInstallation::new(
        Utf8Path::new("/usr/bin/java").to_owned(),
        fixture.build.clone(),
    );
    let mismatch = JavaOracle::new(
        mismatch_installation,
        fixture.repository.clone(),
        mismatch_expectation(&fixture),
    )
    .answer(&batch());
    observed.insert(failure_variant(&mismatch));

    assert_eq!(
        observed,
        [
            "oracle_unavailable",
            "oracle_timeout",
            "oracle_crash",
            "pin_mismatch"
        ]
        .into_iter()
        .collect(),
        "every batch failure variant should be produced by one launch scenario"
    );
}
