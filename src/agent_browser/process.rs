//! Bounded subprocess execution for the browser adapter.
//!
//! Standard input is written from a detached thread, so a full pipe cannot
//! deadlock the parent. Standard output and error are drained concurrently,
//! each capped at 64 KiB, and collected under the same deadline as the child.
//! A timed-out or unreadable child is terminated as a process group and reaped
//! within a bounded grace period. Waiting, reaping and draining share one
//! absolute deadline, so their waits cannot spend the budget and then add a
//! fresh grace on top. Synchronous termination commands have no interruptible
//! form and can start after or overrun the deadline (the accepted residual in
//! issue #25). A termination that cannot be confirmed is a transport failure,
//! never a timeout.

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
        // One absolute deadline bounds the waits, reap and drain. The teardown
        // graces are reserved from the budget in advance, so their waits cannot
        // spend the budget and then add a fresh grace on top; synchronous
        // termination commands can still start after or overrun the deadline
        // (the accepted residual in issue #25). A short budget instead keeps
        // half of itself for the wait, because killing a child that had almost
        // finished is worse than a brief overrun.
        let started = Instant::now();
        let (deadline, budget) = representable_deadline(started, spec.deadline);
        let teardown = REAP_GRACE + COLLECT_GRACE;
        let wait_budget = (budget / 2).max(budget.saturating_sub(teardown));
        let (sender, receiver) = mpsc::channel();
        // A worker that cannot be spawned leaves the already-started child
        // without its pipes drained, so it must be terminated and reaped here.
        let setup = start_writer(&mut child, spec.stdin.clone())
            .and_then(|()| start_reader(&mut child, false, sender.clone()))
            .and_then(|()| start_reader(&mut child, true, sender));
        if let Err(failure) = setup {
            // The child has started, so it must be terminated and reaped even
            // though its pipes are incomplete; a teardown failure is retained
            // alongside the setup failure rather than silently discarded.
            return Err(match terminate(&mut child, deadline) {
                Ok(()) => failure,
                Err(cleanup) => {
                    MeasurementFailure::Transport(format!("{failure}; teardown failed: {cleanup}"))
                }
            });
        }
        let wait = WaitOutcome::classify(child.wait_timeout(wait_budget));
        if wait.is_unsettled()
            && let Err(cleanup) = terminate(&mut child, deadline)
        {
            return Err(MeasurementFailure::Transport(format!(
                "cannot terminate the measurement process: {cleanup}"
            )));
        }
        // The drain shares the absolute deadline. A timed-out child was killed,
        // so its output is irrelevant and a drain that could not finish is not
        // an additional failure: the timeout is reported with precedence, which
        // is why the drain needs no grace past the deadline.
        let collected = collect(&receiver, &mut child, deadline);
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
        let (stdout, is_truncated) = collected?;
        Ok(ProcessOutput {
            status: wait.status,
            stdout,
            is_truncated,
        })
    }
}

/// The largest budget a run will attempt to represent.
///
/// `Instant + Duration` panics when the sum is outside the platform's range, so
/// a caller-supplied budget (up to `Duration::MAX`) is capped first. No runner
/// needs more than a day, and every real budget is far shorter.
const MAX_RUN_BUDGET: Duration = Duration::from_hours(24);

/// Returns the absolute deadline and the budget actually granted.
///
/// A budget the platform cannot add to `started` is treated as already spent,
/// so the run reports a bounded timeout rather than panicking.
fn representable_deadline(started: Instant, requested: Duration) -> (Instant, Duration) {
    let granted = requested.min(MAX_RUN_BUDGET);
    started
        .checked_add(granted)
        .map_or((started, Duration::ZERO), |deadline| (deadline, granted))
}

fn spawn_failure(spec: &ProcessSpec, error: &std::io::Error) -> MeasurementFailure {
    if error.kind() == std::io::ErrorKind::NotFound {
        MeasurementFailure::Unavailable(format!("cannot start {}: {error}", spec.program.display()))
    } else {
        MeasurementFailure::Transport(format!("cannot start {}: {error}", spec.program.display()))
    }
}

/// Spawns a detached worker, reporting an operating-system refusal.
fn spawn_worker(
    task: impl FnOnce() + Send + 'static,
    stream: &str,
) -> Result<(), MeasurementFailure> {
    thread::Builder::new()
        .spawn(task)
        .map(drop)
        .map_err(|error| {
            MeasurementFailure::Transport(format!("cannot start the {stream} worker: {error}"))
        })
}

fn start_writer(child: &mut Child, input: Vec<u8>) -> Result<(), MeasurementFailure> {
    let mut stdin = child
        .stdin
        .take()
        .ok_or_else(|| MeasurementFailure::Transport("standard input is unavailable".to_owned()))?;
    // The writer is detached: the child's exit closes the read end, so a
    // blocked write fails rather than trapping the adapter in a join.
    spawn_worker(
        move || {
            drop(stdin.write_all(&input));
        },
        "standard input",
    )
}

fn start_reader(
    child: &mut Child,
    is_stderr: bool,
    sender: mpsc::Sender<(bool, Vec<u8>, bool)>,
) -> Result<(), MeasurementFailure> {
    let (stream, reader) = if is_stderr {
        let reader = child.stderr.take().ok_or_else(|| {
            MeasurementFailure::Transport("standard error is unavailable".to_owned())
        })?;
        ("standard error", ChildStream::Stderr(reader))
    } else {
        let reader = child.stdout.take().ok_or_else(|| {
            MeasurementFailure::Transport("standard output is unavailable".to_owned())
        })?;
        ("standard output", ChildStream::Stdout(reader))
    };
    spawn_worker(
        move || {
            let (bytes, truncated) = read_limited(reader);
            drop(sender.send((is_stderr, bytes, truncated)));
        },
        stream,
    )
}

/// One owned child pipe, so both readers share one worker-spawn path.
enum ChildStream {
    /// Standard output.
    Stdout(std::process::ChildStdout),
    /// Standard error.
    Stderr(std::process::ChildStderr),
}

impl Read for ChildStream {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        match self {
            Self::Stdout(reader) => reader.read(buffer),
            Self::Stderr(reader) => reader.read(buffer),
        }
    }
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
                let detail = match terminate(child, deadline) {
                    Ok(()) => "the measurement process left its output streams open".to_owned(),
                    Err(error) => format!(
                        "the measurement process left its output streams open; teardown failed: \
                         {error}"
                    ),
                };
                return Err(MeasurementFailure::Transport(detail));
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

/// Terminates the child and its group, returning any teardown failure.
///
/// The reap wait is capped by `absolute` so it does not add a fresh grace past
/// the run's budget. The synchronous termination commands and `child.kill`
/// have no interruptible form and can start after or overrun the deadline
/// (the accepted residual in issue #25). A child already reaped by the wait
/// still has its process group signalled so lingering descendants release the
/// output pipes.
fn terminate(child: &mut Child, absolute: Instant) -> Result<(), String> {
    let mut failures = Vec::new();
    let is_reaped = child.try_wait().ok().flatten().is_some();
    // The subprocess runner owns this direct group signal because it signals
    // the process group it just spawned, rather than a table-scanned survivor;
    // the adapter's ProcessTable seam remains for ownership scans.
    #[cfg(unix)]
    if let Err(error) = super::termination::kill_group(child.id()) {
        failures.push(error);
    }
    if !is_reaped {
        if let Err(error) = child.kill() {
            failures.push(format!("cannot kill child: {error}"));
        }
        let reap = REAP_GRACE.min(absolute.saturating_duration_since(Instant::now()));
        match child.wait_timeout(reap.max(Duration::from_millis(1))) {
            Ok(Some(_)) => {}
            Ok(None) => failures.push("the child was not reaped within its grace".to_owned()),
            Err(error) => failures.push(format!("cannot wait for child: {error}")),
        }
    }
    if failures.is_empty() {
        Ok(())
    } else {
        Err(failures.join("; "))
    }
}
