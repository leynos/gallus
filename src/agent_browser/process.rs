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
    panic::{AssertUnwindSafe, catch_unwind, resume_unwind},
    path::PathBuf,
    process::{Child, Command, Stdio},
    sync::{Arc, mpsc},
    time::{Duration, Instant},
};

pub(crate) use super::process_deadline::Deadline;
use super::{
    process_launch::{Launch, launch},
    process_outcome::{Collection, resolve, termination_failure},
    process_reap::{REAP_GRACE, ReapHooks, Teardown, terminate},
    process_streams::{emit_started, start_streams},
    process_wait::{receive_stream, wait_for_child, wait_for_handoff},
    trace::{Clock, SystemClock},
};
use crate::case::{BatchOutcome, CancellationToken, MeasurementFailure};

/// The byte cap for each standard stream.
pub(crate) const STREAM_LIMIT: usize = 64 * 1024;
/// The post-exit drain budget; also the most the reap may take.
const COLLECT_GRACE: Duration = Duration::from_secs(2);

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
    pub(crate) deadline: Deadline,
    /// An optional per-invocation cancellation token.
    ///
    /// Cleanup passes `None` when the cancellation that started it is already
    /// set, so teardown is never cut short by that cancellation. A later
    /// cancellation still stops an in-flight close.
    pub(crate) cancellation: Option<CancellationToken>,
    /// An optional event emitted once the child has started, its standard
    /// input has been handed off, and its pipes are draining, used to signal
    /// an observable readiness wait start.
    pub(crate) started_event: Option<StartedEvent>,
}

/// A structured event emitted after a child has started and its standard
/// input has been handed off.
#[derive(Debug, Clone, Copy)]
pub(crate) struct StartedEvent {
    /// The adapter identity for correlation.
    pub(crate) adapter_id: u64,
    /// The lease generation for correlation.
    pub(crate) generation: u64,
    /// The bounded stage name (`setup`, `readiness`, or `probe`).
    pub(crate) stage: &'static str,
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

/// A process failure paired with the aggregate batch outcome observed before
/// the failure, so a non-zero exit is not lost during output collection.
#[derive(Debug)]
pub(crate) struct ProcessFailure {
    failure: MeasurementFailure,
    observed_batch: BatchOutcome,
    is_launched: bool,
}

impl ProcessFailure {
    pub(crate) const fn new(failure: MeasurementFailure, observed_batch: BatchOutcome) -> Self {
        Self {
            failure,
            observed_batch,
            is_launched: true,
        }
    }

    pub(crate) const fn unobserved(failure: MeasurementFailure) -> Self {
        Self::new(failure, BatchOutcome::Unobserved)
    }

    /// Builds a failure for a launch rejected before any child was spawned.
    pub(crate) const fn before_launch(failure: MeasurementFailure) -> Self {
        Self {
            failure,
            observed_batch: BatchOutcome::Unobserved,
            is_launched: false,
        }
    }

    pub(crate) const fn failure(&self) -> &MeasurementFailure { &self.failure }

    pub(crate) const fn observed_batch(&self) -> BatchOutcome { self.observed_batch }

    pub(crate) const fn is_launched(&self) -> bool { self.is_launched }

    pub(crate) fn into_failure(self) -> MeasurementFailure { self.failure }
}

/// Runs one bounded subprocess.
pub(crate) trait ProcessRunner: Send + Sync {
    fn run(&self, spec: &ProcessSpec) -> Result<ProcessOutput, MeasurementFailure>;

    /// Runs one bounded subprocess while retaining the observed batch outcome
    /// alongside any failure. Runners without separate observation fall back to
    /// `Unobserved`.
    fn run_observed(&self, spec: &ProcessSpec) -> Result<ProcessOutput, ProcessFailure> {
        self.run(spec).map_err(ProcessFailure::unobserved)
    }
}

/// The production runner.
pub(crate) struct SystemRunner {
    clock: Arc<dyn Clock>,
    hooks: ReapHooks,
}

impl SystemRunner {
    /// Builds a runner whose waits and deadlines follow the injected clock.
    pub(crate) fn new(clock: Arc<dyn Clock>) -> Self {
        Self {
            clock,
            hooks: ReapHooks::production(),
        }
    }

    /// Builds a runner with an injected reap wait so a test can force the
    /// unconfirmed-teardown ownership path deterministically.
    #[cfg(test)]
    pub(crate) fn with_reap_wait(
        clock: Arc<dyn Clock>,
        reap_wait: super::process_reap::ReapWait,
    ) -> Self {
        Self {
            clock,
            hooks: ReapHooks {
                wait: reap_wait,
                ..ReapHooks::production()
            },
        }
    }
}

impl Default for SystemRunner {
    fn default() -> Self { Self::new(Arc::new(SystemClock)) }
}

/// Builds the child command with its environment and, on Unix, its own group.
pub(super) fn build_command(spec: &ProcessSpec) -> Command {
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
        self.run_observed(spec)
            .map_err(ProcessFailure::into_failure)
    }

    fn run_observed(&self, spec: &ProcessSpec) -> Result<ProcessOutput, ProcessFailure> {
        let clock = self.clock.as_ref();
        let Launch {
            started,
            deadline,
            budget,
            mut child,
        } = launch(spec, clock)?;
        // One absolute deadline bounds the waits, reap and drain. The wait
        // budget is anchored to `started`, so spawn and pipe setup time cannot
        // grant the child a fresh deadline. The teardown graces are reserved
        // from the budget in advance, so their waits cannot spend the budget
        // and then add a fresh grace on top; synchronous termination commands
        // can still start after or overrun the deadline (the accepted residual
        // in issue #25). A short budget instead keeps half of itself for the
        // wait, because killing a child that had almost finished is worse than
        // a brief overrun.
        let teardown_graces = REAP_GRACE + COLLECT_GRACE;
        let wait_budget = (budget / 2).max(budget.saturating_sub(teardown_graces));
        let wait_deadline = started
            .checked_add(wait_budget)
            .map_or(Some(deadline), |limit| Some(limit.min(deadline)));
        let (sender, receiver) = mpsc::channel();
        // A worker that cannot be spawned leaves the already-started child
        // without its pipes drained, so it must be terminated and reaped here.
        let setup = start_streams(&mut child, spec.stdin.clone(), sender);
        let teardown = Teardown::new(deadline, clock, self.hooks);
        let handoff = match setup {
            Ok(handoff) => handoff,
            Err(failure) => return Err(setup_teardown_failure(child, failure, teardown)),
        };
        let handed_off =
            wait_for_handoff(&handoff, wait_deadline, spec.cancellation.as_ref(), clock);
        if handed_off {
            child = emit_started_guarded(spec.started_event, child, teardown);
        }
        let wait = wait_for_child(&mut child, wait_deadline, spec.cancellation.as_ref(), clock);
        if wait.is_unsettled() {
            child = match terminate(child, teardown) {
                Ok(reaped) => reaped,
                Err(cleanup) => {
                    return Err(ProcessFailure::unobserved(termination_failure(
                        &wait,
                        cleanup.detail(),
                    )));
                }
            };
        }
        // The drain shares the absolute deadline. A timed-out or cancelled
        // child was killed, so its output is irrelevant, but a teardown failure
        // that leaves termination unconfirmed must still outrank either.
        let collected = collect(
            &receiver,
            child,
            CollectionBudget {
                absolute: deadline,
                cancellation: spec.cancellation.as_ref(),
                clock,
                teardown,
            },
        );
        resolve(wait, collected)
    }
}

/// Terminates the child after a setup failure, retaining any teardown failure
/// detail alongside the setup failure.
fn setup_teardown_failure(
    child: Child,
    failure: MeasurementFailure,
    teardown: Teardown<'_>,
) -> ProcessFailure {
    match terminate(child, teardown) {
        Ok(_) => ProcessFailure::unobserved(failure),
        Err(cleanup) => ProcessFailure::unobserved(MeasurementFailure::Transport(format!(
            "{failure}; teardown failed: {cleanup}"
        ))),
    }
}

/// Emits the start event, terminating and reaping the direct child if the
/// tracing callback panics so no spawned process is left unreaped.
///
/// The child is moved into the termination so that, when the reap wait fails,
/// the returned teardown failure retains ownership until its drop hands the
/// child to the deferred reaper. Unwinding therefore never drops an unreaped
/// handle.
fn emit_started_guarded(
    maybe_event: Option<StartedEvent>,
    child: Child,
    teardown: Teardown<'_>,
) -> Child {
    if let Err(payload) = catch_unwind(AssertUnwindSafe(|| emit_started(maybe_event))) {
        drop(terminate(child, teardown));
        resume_unwind(payload);
    }
    child
}

/// Reports whether the launch token is already cancelled.
pub(super) fn is_cancelled(spec: &ProcessSpec) -> bool {
    spec.cancellation
        .as_ref()
        .is_some_and(CancellationToken::is_cancelled)
}

/// Builds the pre-launch failure for an expired launch, keeping cancellation
/// ahead of timeout without spawning a child.
pub(super) fn expired_launch_failure(spec: &ProcessSpec) -> MeasurementFailure {
    if is_cancelled(spec) {
        MeasurementFailure::Cancelled {
            batch: BatchOutcome::Unobserved,
        }
    } else {
        MeasurementFailure::Timeout {
            phase: "batch".to_owned(),
        }
    }
}

pub(super) fn spawn_failure(spec: &ProcessSpec, error: &std::io::Error) -> MeasurementFailure {
    if error.kind() == std::io::ErrorKind::NotFound {
        MeasurementFailure::Unavailable(format!("cannot start {}: {error}", spec.program.display()))
    } else {
        MeasurementFailure::Transport(format!("cannot start {}: {error}", spec.program.display()))
    }
}

/// The deadline, cancellation and clock shared by stream collection.
#[derive(Clone, Copy)]
struct CollectionBudget<'a> {
    absolute: Instant,
    cancellation: Option<&'a CancellationToken>,
    clock: &'a dyn Clock,
    teardown: Teardown<'a>,
}

fn collect(
    receiver: &mpsc::Receiver<(bool, Vec<u8>, bool)>,
    child: Child,
    budget: CollectionBudget<'_>,
) -> Collection {
    let CollectionBudget {
        absolute,
        cancellation,
        clock,
        teardown,
    } = budget;
    // The drain is capped by a short post-exit grace but never past the run's
    // absolute deadline, so neither a lingering descendant nor a timed-out
    // close can keep the reader open beyond the run budget.
    let deadline = (clock.now() + COLLECT_GRACE).min(absolute);
    let mut stdout = None;
    let mut stderr_truncated = false;
    for _ in 0..2 {
        let Some((is_stderr, bytes, truncated)) =
            receive_stream(receiver, deadline, cancellation, clock)
        else {
            let cancelled = cancellation.is_some_and(CancellationToken::is_cancelled);
            return Collection::Open {
                teardown: terminate(child, teardown)
                    .map(|_| ())
                    .map_err(|failure| failure.detail().to_owned()),
                cancelled,
            };
        };
        if is_stderr {
            stderr_truncated = truncated;
        } else {
            stdout = Some((bytes, truncated));
        }
    }
    let (stdout_bytes, stdout_truncated) = stdout.unwrap_or((Vec::new(), true));
    Collection::Complete {
        stdout: stdout_bytes,
        is_truncated: stdout_truncated || stderr_truncated,
    }
}
