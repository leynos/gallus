//! Bounded subprocess execution for the browser adapter.
//!
//! Standard input is written from a detached thread, so a full pipe cannot
//! deadlock the parent. Standard output and error are drained concurrently,
//! each capped at 64 KiB; a run that exceeds the cap is reported as truncated
//! rather than being trusted. A deadline kills the whole process group.

use std::{
    io::{Read, Write as _},
    path::PathBuf,
    process::{Command, Stdio},
    thread,
    time::Duration,
};

use wait_timeout::ChildExt;

use crate::case::MeasurementFailure;

/// The byte cap for each standard stream.
pub(crate) const STREAM_LIMIT: usize = 64 * 1024;

/// One bounded subprocess request.
pub(crate) struct ProcessSpec {
    /// The absolute program path.
    pub(crate) program: PathBuf,
    /// Positional arguments.
    pub(crate) arguments: Vec<String>,
    /// The complete child environment.
    pub(crate) environment: Vec<(String, String)>,
    /// The working directory, when one is required.
    pub(crate) working_directory: Option<PathBuf>,
    /// Bytes written to standard input before it closes.
    pub(crate) stdin: Vec<u8>,
    /// The wall-clock deadline.
    pub(crate) deadline: Duration,
}

/// The observed process result.
pub(crate) struct ProcessOutput {
    /// The exit code, or `None` when the child was signalled.
    pub(crate) status: Option<i32>,
    /// Bounded standard output.
    pub(crate) stdout: Vec<u8>,
    /// Bounded standard error.
    pub(crate) stderr: Vec<u8>,
    /// Whether either stream exceeded its cap.
    pub(crate) is_truncated: bool,
}

/// Runs one bounded subprocess.
pub(crate) trait ProcessRunner: Send + Sync {
    fn run(&self, spec: &ProcessSpec) -> Result<ProcessOutput, MeasurementFailure>;
}

/// The production runner.
pub(crate) struct SystemRunner;

impl ProcessRunner for SystemRunner {
    fn run(&self, spec: &ProcessSpec) -> Result<ProcessOutput, MeasurementFailure> {
        let mut command = Command::new(&spec.program);
        command
            .args(&spec.arguments)
            .env_clear()
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        for (name, value) in &spec.environment {
            command.env(name, value);
        }
        if let Some(directory) = &spec.working_directory {
            command.current_dir(directory);
        }
        #[cfg(unix)]
        {
            use std::os::unix::process::CommandExt as _;
            command.process_group(0);
        }
        let mut child = command.spawn().map_err(|error| {
            if error.kind() == std::io::ErrorKind::NotFound {
                MeasurementFailure::Unavailable(format!(
                    "cannot start {}: {error}",
                    spec.program.display()
                ))
            } else {
                MeasurementFailure::Transport(format!(
                    "cannot start {}: {error}",
                    spec.program.display()
                ))
            }
        })?;
        start_writer(&mut child, spec.stdin.clone())?;
        let stdout_reader = child.stdout.take().ok_or_else(|| {
            MeasurementFailure::Transport("standard output is unavailable".to_owned())
        })?;
        let stderr_reader = child.stderr.take().ok_or_else(|| {
            MeasurementFailure::Transport("standard error is unavailable".to_owned())
        })?;
        let out_reader = thread::spawn(move || read_limited(stdout_reader));
        let err_reader = thread::spawn(move || read_limited(stderr_reader));
        let (status, timed_out) = wait(&mut child, spec.deadline);
        let (stdout, stdout_truncated) = join_reader(out_reader);
        let (stderr, stderr_truncated) = join_reader(err_reader);
        if timed_out {
            return Err(MeasurementFailure::Timeout {
                phase: "batch".to_owned(),
            });
        }
        Ok(ProcessOutput {
            status,
            stdout,
            stderr,
            is_truncated: stdout_truncated || stderr_truncated,
        })
    }
}

fn start_writer(child: &mut std::process::Child, input: Vec<u8>) -> Result<(), MeasurementFailure> {
    let mut stdin = child
        .stdin
        .take()
        .ok_or_else(|| MeasurementFailure::Transport("standard input is unavailable".to_owned()))?;
    // The writer is detached: the child's exit closes the read end, so a
    // blocked write fails rather than trapping the adapter in a join.
    thread::spawn(move || {
        drop(stdin.write_all(&input));
    });
    Ok(())
}

fn wait(child: &mut std::process::Child, deadline: Duration) -> (Option<i32>, bool) {
    if let Ok(Some(status)) = child.wait_timeout(deadline) {
        (status.code(), false)
    } else {
        kill_group(child);
        drop(child.wait());
        (None, true)
    }
}

#[cfg(unix)]
fn kill_group(child: &std::process::Child) {
    let pid = child.id();
    drop(
        Command::new("kill")
            .arg("-KILL")
            .arg(format!("-{pid}"))
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status(),
    );
    drop(
        Command::new("kill")
            .arg("-KILL")
            .arg(pid.to_string())
            .status(),
    );
}

#[cfg(not(unix))]
fn kill_group(child: &std::process::Child) { drop(child.kill()); }

fn read_limited(mut reader: impl Read) -> (Vec<u8>, bool) {
    let mut bytes = Vec::new();
    let limit = u64::try_from(STREAM_LIMIT).unwrap_or(u64::MAX);
    let mut bounded = reader.by_ref().take(limit.saturating_add(1));
    if bounded.read_to_end(&mut bytes).is_err() {
        return (bytes, true);
    }
    if bytes.len() > STREAM_LIMIT {
        bytes.truncate(STREAM_LIMIT);
        return (bytes, true);
    }
    (bytes, false)
}

fn join_reader(handle: thread::JoinHandle<(Vec<u8>, bool)>) -> (Vec<u8>, bool) {
    handle.join().unwrap_or_else(|_| (Vec::new(), true))
}
