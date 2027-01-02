//! Bounded process execution for one case's three measurement stages.
//!
//! The adapter keeps its slot and quarantine policy in `mod.rs`; this module
//! owns the `setup`, `readiness`, and `probe` stages, command encoding, the
//! process spec, progress publication, and batch failure events. A failed or
//! cancelled stage prevents later stages from starting, and the aggregate
//! batch outcome is completed only after the whole sequence succeeds.

use std::time::{Duration, Instant};

use super::{
    AgentBrowserAdapter,
    CaseRun,
    Lease,
    commands::{self, as_json},
    lease::environment,
    process::{Deadline, ProcessFailure, ProcessOutput, ProcessSpec, StartedEvent},
    protocol::{self, CommandArgs, Row},
    rows,
    trace::{duration_millis, duration_millis_f64, failure_category, record_stage_cancellation},
};
use crate::case::{BatchOutcome, CaseRequest, Measurement, MeasurementFailure};

#[path = "execute_progress.rs"]
mod progress;
use progress::BatchProgress;

/// The bounded names of the three measurement stages.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Stage {
    Setup,
    Readiness,
    Probe,
}

impl Stage {
    const fn name(self) -> &'static str {
        match self {
            Self::Setup => "setup",
            Self::Readiness => "readiness",
            Self::Probe => "probe",
        }
    }
}

/// The bounded phase reported when the whole-case budget expires before any
/// measurement stage launches.
pub(super) const LAUNCH_TIMEOUT_PHASE: &str = "dispatch";

/// The result of the staged measurement, before cleanup.
pub(super) struct Execution {
    /// The aggregate batch outcome across all stages.
    pub(super) batch: BatchOutcome,
    /// The measurement produced by the probe pass, or its failure.
    pub(super) measured: Result<Measurement, MeasurementFailure>,
    /// Whether any measurement batch was launched, so cleanup knows whether a
    /// session may need a graceful close.
    pub(super) has_launched: bool,
}

/// Builds the failure recorded when the deadline expires before a stage launch.
pub(super) fn launch_timeout_failure() -> MeasurementFailure {
    MeasurementFailure::Timeout {
        phase: LAUNCH_TIMEOUT_PHASE.to_owned(),
    }
}

/// Builds the execution outcome for a deadline that expired before launch.
pub(super) fn timed_out_before_launch(run: &CaseRun) -> Execution {
    let failure = launch_timeout_failure();
    run.publish_failure_with_batch(BatchOutcome::Unobserved, &failure);
    Execution {
        batch: BatchOutcome::Unobserved,
        measured: Err(failure),
        has_launched: false,
    }
}

/// One stage's shared inputs, grouped so each stage reads as a short story.
struct StageContext<'a> {
    adapter: &'a AgentBrowserAdapter,
    lease: &'a Lease,
    run: &'a CaseRun,
    deadline: Deadline,
    progress: BatchProgress,
    has_launched: bool,
}

/// Selects the absolute measurement deadline shared by every stage launch.
///
/// When the configured budget cannot be represented as an instant, the runner
/// keeps its bounded relative-budget path instead of panicking.
fn measurement_deadline(adapter: &AgentBrowserAdapter, started: Instant) -> Deadline {
    let budget = adapter
        .config
        .case_budget
        .saturating_sub(adapter.config.cleanup_budget);
    started.checked_add(budget).map_or_else(
        || Deadline::after(adapter.measurement_remaining_at(started)),
        Deadline::at,
    )
}

impl<'a> StageContext<'a> {
    fn new(
        adapter: &'a AgentBrowserAdapter,
        lease: &'a Lease,
        run: &'a CaseRun,
        started: Instant,
    ) -> Self {
        Self {
            adapter,
            lease,
            run,
            deadline: measurement_deadline(adapter, started),
            progress: BatchProgress::new(),
            has_launched: false,
        }
    }

    fn remaining(&self) -> Duration { self.deadline.remaining_at(self.adapter.support.clock.now()) }

    fn setup(&mut self, request: &CaseRequest<'_>) -> Result<bool, MeasurementFailure> {
        let commands = self.check_result(commands::setup(request))?;
        let rows = self.run_stage(&commands, Stage::Setup)?;
        let mobile = self.check_result(rows::setup_mobile(&rows))?;
        self.publish_batch(self.progress.interim_outcome());
        Ok(mobile)
    }

    fn readiness(&mut self, request: &CaseRequest<'_>) -> Result<(), MeasurementFailure> {
        let remaining = self.remaining();
        let timeout = remaining.min(self.adapter.config.readiness_budget);
        let commands = self.check_result(commands::readiness(request, timeout))?;
        let rows = self.run_stage(&commands, Stage::Readiness)?;
        self.check_result(rows::readiness_ok(&rows))?;
        self.publish_batch(self.progress.interim_outcome());
        Ok(())
    }

    fn probe(&mut self, request: &CaseRequest<'_>, mobile: bool) -> Execution {
        let result = self.run_probe_stage(request, mobile);
        let batch = self.progress.outcome();
        match result {
            Ok(measurement) => Execution {
                batch,
                measured: Ok(measurement),
                has_launched: self.has_launched,
            },
            Err(failure) => {
                self.run.publish_failure_with_batch(batch, &failure);
                Execution {
                    batch,
                    measured: Err(failure),
                    has_launched: self.has_launched,
                }
            }
        }
    }

    fn run_probe_stage(
        &mut self,
        request: &CaseRequest<'_>,
        mobile: bool,
    ) -> Result<Measurement, MeasurementFailure> {
        let commands = self.check_result(commands::probe(request))?;
        let rows = self.run_stage(&commands, Stage::Probe)?;
        let provisional = self.lease.evidence(self.progress.interim_outcome());
        let mut measurement =
            self.check_result(rows::measurement_from_probe(&rows, mobile, provisional))?;
        self.progress.mark_probe_validated();
        measurement.evidence = self.lease.evidence(self.progress.outcome());
        self.run.publish_measurement(&measurement);
        Ok(measurement)
    }

    fn run_stage(
        &mut self,
        commands: &[CommandArgs],
        stage: Stage,
    ) -> Result<Vec<Row>, MeasurementFailure> {
        self.reject_if_cancelled(stage)?;
        if self.remaining().is_zero() {
            let failure = MeasurementFailure::Timeout {
                phase: "batch".to_owned(),
            };
            self.progress
                .record_failure(&failure, BatchOutcome::Unobserved);
            self.emit_failure(stage, &failure, Duration::ZERO);
            return Err(failure);
        }
        let input = self.check_result(batch_input(commands))?;
        let spec = self.process_spec(input, stage);
        let span = tracing::info_span!(
            "agent_browser.batch",
            adapter_id = self.adapter.id,
            generation = self.lease.generation,
            phase = stage.name()
        );
        let _batch_span = span.enter();
        let output = match self.run_batched(&spec, stage) {
            Ok(output) => {
                self.has_launched = true;
                output
            }
            Err(failure) => {
                if failure.is_launched() {
                    self.has_launched = true;
                }
                self.progress
                    .record_failure(failure.failure(), failure.observed_batch());
                return Err(failure.into_failure());
            }
        };
        let exit = output.status;
        match protocol::parse(&output.stdout, commands, exit, output.is_truncated) {
            Ok(rows) => {
                self.progress.observe(exit, true);
                Ok(rows)
            }
            Err(error) => {
                self.progress.observe(exit, false);
                Err(MeasurementFailure::Protocol(error.to_string()))
            }
        }
    }

    /// Stops a cancelled stage before launch and publishes the failure.
    fn reject_if_cancelled(&mut self, stage: Stage) -> Result<(), MeasurementFailure> {
        if !self.run.is_cancelled() {
            return Ok(());
        }
        self.progress.mark_failed();
        let failure = MeasurementFailure::Cancelled {
            batch: BatchOutcome::Unobserved,
        };
        record_stage_cancellation(self.adapter.id, self.lease.generation, stage.name());
        Err(failure)
    }

    fn process_spec(&self, input: Vec<u8>, stage: Stage) -> ProcessSpec {
        ProcessSpec {
            program: self.adapter.config.executable.clone(),
            arguments: self.adapter.arguments(self.lease),
            environment: environment(self.lease),
            working_directory: Some(self.lease.base.clone()),
            stdin: input,
            deadline: self.deadline,
            cancellation: Some(self.run.token()),
            started_event: Some(StartedEvent {
                adapter_id: self.adapter.id,
                generation: self.lease.generation,
                stage: stage.name(),
            }),
        }
    }

    fn run_batched(
        &self,
        spec: &ProcessSpec,
        stage: Stage,
    ) -> Result<ProcessOutput, ProcessFailure> {
        let started = self.adapter.support.clock.now();
        match self.adapter.support.runner.run_observed(spec) {
            Ok(output) => {
                let elapsed = self.elapsed_since(started);
                self.emit_completed(stage, output.status, elapsed);
                Ok(output)
            }
            Err(error) => {
                let elapsed = self.elapsed_since(started);
                self.emit_failure(stage, error.failure(), elapsed);
                Err(error)
            }
        }
    }

    fn elapsed_since(&self, started: Instant) -> Duration {
        self.adapter
            .support
            .clock
            .now()
            .saturating_duration_since(started)
    }

    fn emit_completed(&self, stage: Stage, status: Option<i32>, elapsed: Duration) {
        let adapter_id = self.adapter.id;
        let generation = self.lease.generation;
        metrics::histogram!(
            "gallus.browser.batch.duration_ms",
            "phase" => stage.name()
        )
        .record(duration_millis_f64(elapsed));
        tracing::debug!(
            adapter_id,
            generation,
            phase = stage.name(),
            elapsed_ms = duration_millis(elapsed),
            exit_status = ?status,
            "browser batch completed"
        );
    }

    fn emit_failure(&self, stage: Stage, error: &MeasurementFailure, elapsed: Duration) {
        let adapter_id = self.adapter.id;
        let generation = self.lease.generation;
        tracing::warn!(
            adapter_id,
            generation,
            phase = stage.name(),
            category = failure_category(error),
            elapsed_ms = duration_millis(elapsed),
            "browser batch failed"
        );
    }

    const fn check_result<T>(
        &mut self,
        result: Result<T, MeasurementFailure>,
    ) -> Result<T, MeasurementFailure> {
        if let Err(failure) = &result {
            self.progress
                .record_failure(failure, BatchOutcome::Unobserved);
        }
        result
    }

    fn publish_batch(&self, batch: BatchOutcome) { self.run.update_batch(batch); }
}

/// The inputs shared by the three stages of one measurement.
pub(super) struct StageInputs<'a> {
    /// The lease whose session the stages drive.
    pub(super) lease: &'a Lease,
    /// The case request being measured.
    pub(super) request: &'a CaseRequest<'a>,
    /// The monotonic start used for whole-case deadline accounting.
    pub(super) started: Instant,
    /// The supervised run receiving progress updates.
    pub(super) run: &'a CaseRun,
}

impl AgentBrowserAdapter {
    /// Runs setup, readiness, and probe against one leased session.
    ///
    /// Each stage validates its own response; a failed or cancelled stage
    /// prevents later stages from starting. The readiness wait timeout is
    /// capped by the remaining measurement allowance, and every stage emits a
    /// structured start event.
    pub(super) fn execute_stages(&self, inputs: &StageInputs<'_>) -> Execution {
        let request = inputs.request;
        let run = inputs.run;
        let mut context = StageContext::new(self, inputs.lease, run, inputs.started);
        let mobile = match context.setup(request) {
            Ok(mobile) => mobile,
            Err(failure) => return early(&context, failure, run),
        };
        if let Err(failure) = context.readiness(request) {
            return early(&context, failure, run);
        }
        context.probe(request, mobile)
    }
}

/// Publishes a stage failure and its aggregate batch together, then shapes the
/// early execution result.
fn early(context: &StageContext<'_>, failure: MeasurementFailure, run: &CaseRun) -> Execution {
    let batch = context.progress.outcome();
    run.publish_failure_with_batch(batch, &failure);
    Execution {
        batch,
        measured: Err(failure),
        has_launched: context.has_launched,
    }
}

fn batch_input(commands: &[CommandArgs]) -> Result<Vec<u8>, MeasurementFailure> {
    let input = serde_json::to_vec(&as_json(commands)).map_err(|error| {
        MeasurementFailure::Protocol(format!("cannot encode the batch request: {error}"))
    })?;
    if input.len() > protocol::MAX_BATCH_BYTES {
        return Err(MeasurementFailure::Protocol(
            "the batch request exceeds its byte cap".to_owned(),
        ));
    }
    Ok(input)
}
