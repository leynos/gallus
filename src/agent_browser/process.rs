//! Bounded subprocess execution for the browser adapter.
//!
//! Standard input is written from a detached thread, so a full pipe cannot
//! deadlock the parent. Standard output and error are drained concurrently,
//! each capped at 64 KiB, and collected under the same deadline as the child.
//! A timed-out or unreadable child is terminated as a process group and reaped
//! within a bounded grace period. Every phase is capped by one absolute
//! deadline, so a timed-out close cannot spend its budget and then add a reap
//! and a drain on top. A termination that cannot be confirmed is a transport
//! failure, never a timeout.

use std::{
    ffi::OsString,
    io::{Read, Write as _},
    path::PathBuf,
    process::{Child, Command, Stdio},
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};

use wait_timeout::ChildExt;

use crate::case::MeasurementFailure;

/// The byte cap for each standard stream.
pub(crate) const STREAM_LIMIT: usize = 64 * 1024;
/// The post-exit drain budget; also the most the reap may take.
const COLLECT_GRACE: Duration = Duration::from_secs(2);
/// The most a killed child may keep the wait bound before it is abandoned.
const REAP_GRACE: Duration = Duration::from_secs(2);
/// The least time a killed child's streams are drained for, so a timeout is
/// still reported as a timeout when teardown consumes the whole budget.
const DRAIN_FLOOR: Duration = Duration::from_millis(500);

/// One bounded subprocess request.
pub(crate) struct ProcessSpec {
    /// The absolute program path.
    pub(crate) program: PathBuf,
    /// Positional arguments, kept as native operating-system strings.
    pub(crate) arguments: Vec<OsString>,
    /// The complete child environment.
    pub(crate) environment: Vec<(OsString, OsString)>,
    /// The working directory, when one is required.
    pub(crate) working_directory: Option<PathBuf>,
    /// Bytes written to standard input before it closes.
    pub(crate) stdin: Vec<u8>,
    /// The wall-clock deadline.
    pub(crate) deadline: Duration,
}

/// The observed process result.
#[derive(Debug)]
pub(crate) struct ProcessOutput {
    /// The exit code, or `None` when the child was signalled.
    pub(crate) status: Option<i32>,
    /// Bounded standard output.
    pub(crate) stdout: Vec<u8>,
    /// Whether either stream exceeded its cap.
    pub(crate) is_truncated: bool,
}

/// Runs one bounded subprocess.
pub(crate) trait ProcessRunner: Send + Sync {
    fn run(&self, spec: &ProcessSpec) -> Result<ProcessOutput, MeasurementFailure>;
}

/// The production runner.
pub(crate) struct SystemRunner;

/// The outcome of waiting for the child to exit.
struct WaitOutcome {
    status: Option<i32>,
    is_timed_out: bool,
    wait_error: Option<String>,
}

impl WaitOutcome {
    /// Classifies the wait result.
    fn classify(wait: std::io::Result<Option<std::process::ExitStatus>>) -> Self {
        match wait {
            Ok(Some(status)) => Self {
                status: status.code(),
                is_timed_out: false,
                wait_error: None,
            },
            Ok(None) => Self {
                status: None,
                is_timed_out: true,
                wait_error: None,
            },
            Err(error) => Self {
                status: None,
                is_timed_out: false,
                wait_error: Some(error.to_string()),
            },
        }
    }

    /// Whether the child must be terminated before its streams are read.
    const fn is_unsettled(&self) -> bool { self.is_timed_out || self.wait_error.is_some() }
}

/// Builds the child command with its environment and, on Unix, its own group.
fn build_command(spec: &ProcessSpec) -> Command {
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
    command
}

impl ProcessRunner for SystemRunner {
    fn run(&self, spec: &ProcessSpec) -> Result<ProcessOutput, MeasurementFailure> {
        let mut child = build_command(spec)
            .spawn()
            .map_err(|error| spawn_failure(spec, &error))?;
        // One absolute deadline bounds the whole run. The teardown graces are
        // reserved from the budget in advance, so a close that times out cannot
        // spend its budget and then add a reap and a drain on top; a short
        // budget instead keeps half of itself for the wait, because killing a
        // child that had almost finished is worse than a brief overrun.
        let started = Instant::now();
        let deadline = started + spec.deadline;
        let teardown = REAP_GRACE + COLLECT_GRACE;
        let wait_budget = (spec.deadline / 2).max(spec.deadline.saturating_sub(teardown));
        start_writer(&mut child, spec.stdin.clone())?;
        let (sender, receiver) = mpsc::channel();
        start_reader(&mut child, false, sender.clone())?;
        start_reader(&mut child, true, sender)?;
        let wait = WaitOutcome::classify(child.wait_timeout(wait_budget));
        if wait.is_unsettled() && !terminate(&mut child, deadline) {
            return Err(MeasurementFailure::Transport(
                "cannot terminate the measurement process".to_owned(),
            ));
        }
        // The drain shares the absolute deadline. After a kill the readers must
        // still observe the pipes close, so a drain that would otherwise get no
        // time keeps a small floor: without it a timeout would be misreported
        // as a transport failure, and a kill cannot leave a live pipe behind
        // for long enough to matter.
        let drain_deadline = if wait.is_unsettled() {
            deadline.max(Instant::now() + DRAIN_FLOOR)
        } else {
            deadline
        };
        let (stdout, is_truncated) = collect(&receiver, &mut child, drain_deadline)?;
        if let Some(detail) = wait.wait_error {
            return Err(MeasurementFailure::Transport(format!(
                "cannot wait for the measurement process: {detail}"
            )));
        }
        if wait.is_timed_out {
            return Err(MeasurementFailure::Timeout {
                phase: "batch".to_owned(),
            });
        }
        Ok(ProcessOutput {
            status: wait.status,
            stdout,
            is_truncated,
        })
    }
}

fn spawn_failure(spec: &ProcessSpec, error: &std::io::Error) -> MeasurementFailure {
    if error.kind() == std::io::ErrorKind::NotFound {
        MeasurementFailure::Unavailable(format!("cannot start {}: {error}", spec.program.display()))
    } else {
        MeasurementFailure::Transport(format!("cannot start {}: {error}", spec.program.display()))
    }
}

fn start_writer(child: &mut Child, input: Vec<u8>) -> Result<(), MeasurementFailure> {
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

fn start_reader(
    child: &mut Child,
    is_stderr: bool,
    sender: mpsc::Sender<(bool, Vec<u8>, bool)>,
) -> Result<(), MeasurementFailure> {
    if is_stderr {
        let mut reader = child.stderr.take().ok_or_else(|| {
            MeasurementFailure::Transport("standard error is unavailable".to_owned())
        })?;
        thread::spawn(move || {
            let (bytes, truncated) = read_limited(&mut reader);
            drop(sender.send((is_stderr, bytes, truncated)));
        });
    } else {
        let mut reader = child.stdout.take().ok_or_else(|| {
            MeasurementFailure::Transport("standard output is unavailable".to_owned())
        })?;
        thread::spawn(move || {
            let (bytes, truncated) = read_limited(&mut reader);
            drop(sender.send((is_stderr, bytes, truncated)));
        });
    }
    Ok(())
}

fn collect(
    receiver: &mpsc::Receiver<(bool, Vec<u8>, bool)>,
    child: &mut Child,
    absolute: Instant,
) -> Result<(Vec<u8>, bool), MeasurementFailure> {
    // The drain is capped by a short post-exit grace but never past the run's
    // absolute deadline, so neither a lingering descendant nor a timed-out
    // close can keep the reader open beyond the run budget.
    let deadline = (Instant::now() + COLLECT_GRACE).min(absolute);
    let mut stdout = None;
    let mut stderr_truncated = false;
    for _ in 0..2 {
        let remaining = deadline.saturating_duration_since(Instant::now());
        match receiver.recv_timeout(remaining.max(Duration::from_millis(1))) {
            Ok((false, bytes, truncated)) => stdout = Some((bytes, truncated)),
            Ok((true, _bytes, truncated)) => stderr_truncated = truncated,
            Err(_) => {
                let _ = terminate(child, deadline);
                return Err(MeasurementFailure::Transport(
                    "the measurement process left its output streams open".to_owned(),
                ));
            }
        }
    }
    let (stdout_bytes, stdout_truncated) = stdout.unwrap_or((Vec::new(), true));
    Ok((stdout_bytes, stdout_truncated || stderr_truncated))
}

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

/// Terminates the child and its group, returning whether the child was reaped.
///
/// The reap is capped by `absolute`, so teardown after a timed-out close stays
/// inside the run's budget rather than adding a fresh grace on top.
fn terminate(child: &mut Child, absolute: Instant) -> bool {
    #[cfg(unix)]
    {
        let pid = child.id();
        super::termination::kill_group(pid);
    }
    drop(child.kill());
    let reap = REAP_GRACE.min(absolute.saturating_duration_since(Instant::now()));
    child
        .wait_timeout(reap.max(Duration::from_millis(1)))
        .ok()
        .flatten()
        .is_some()
}
