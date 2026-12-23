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
    process::{ProcessOutput, ProcessSpec, StartedEvent},
    protocol::{self, CommandArgs, Row},
    rows,
    trace::{duration_millis, duration_millis_f64, failure_category, record_stage_cancellation},
};
use crate::case::{BatchOutcome, CaseRequest, Measurement, MeasurementFailure};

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

/// The result of the staged measurement, before cleanup.
pub(super) struct Execution {
    /// The aggregate batch outcome across all stages.
    pub(super) batch: BatchOutcome,
    /// The measurement produced by the probe pass, or its failure.
    pub(super) measured: Result<Measurement, MeasurementFailure>,
}

/// Tracks the observed exit status across stages so the aggregate outcome is
/// completed only after the whole sequence succeeds.
struct BatchProgress {
    saw_stage: bool,
    observed_nonzero: Option<i32>,
    all_succeeded: bool,
    probe_validated: bool,
}

impl BatchProgress {
    const fn new() -> Self {
        Self {
            saw_stage: false,
            observed_nonzero: None,
            all_succeeded: true,
            probe_validated: false,
        }
    }

    fn observe(&mut self, status: Option<i32>, succeeded: bool) {
        self.saw_stage = true;
        if let Some(code) = status
            && code != 0
        {
            self.observed_nonzero = Some(code);
        }
        self.all_succeeded = self.all_succeeded && succeeded && status == Some(0);
    }

    /// Records a stage that did not complete, such as a cancellation or a
    /// process error, without an observed exit status.
    const fn mark_failed(&mut self) {
        self.saw_stage = true;
        self.all_succeeded = false;
        self.probe_validated = false;
    }

    /// Records that the probe rows formed a validated measurement.
    const fn mark_probe_validated(&mut self) { self.probe_validated = true; }

    /// Returns the outcome that may be published before the probe stage has
    /// finished. Only an observed non-zero exit is final at this point; a
    /// sequence whose later stages are still pending or were cancelled reads
    /// as unobserved rather than completed.
    const fn interim_outcome(&self) -> BatchOutcome {
        if self.observed_nonzero.is_some() {
            BatchOutcome::Failed
        } else {
            BatchOutcome::Unobserved
        }
    }

    const fn outcome(&self) -> BatchOutcome {
        if self.observed_nonzero.is_some() {
            BatchOutcome::Failed
        } else if self.is_complete() {
            BatchOutcome::Completed
        } else {
            BatchOutcome::Unobserved
        }
    }

    /// Reports whether every stage succeeded and the probe validated.
    const fn is_complete(&self) -> bool {
        self.probe_validated && self.saw_stage && self.all_succeeded
    }
}

/// One stage's shared inputs, grouped so each stage reads as a short story.
struct StageContext<'a> {
    adapter: &'a AgentBrowserAdapter,
    lease: &'a Lease,
    run: &'a CaseRun,
    started: Instant,
    progress: BatchProgress,
}

impl<'a> StageContext<'a> {
    const fn new(
        adapter: &'a AgentBrowserAdapter,
        lease: &'a Lease,
        run: &'a CaseRun,
        started: Instant,
    ) -> Self {
        Self {
            adapter,
            lease,
            run,
            started,
            progress: BatchProgress::new(),
        }
    }

    fn setup(&mut self, request: &CaseRequest<'_>) -> Result<bool, MeasurementFailure> {
        let commands = self.check_result(commands::setup(request))?;
        let budget = self.adapter.measurement_remaining_at(self.started);
        let rows = self.run_stage(&commands, Stage::Setup, budget)?;
        let mobile = self.check_result(rows::setup_mobile(&rows))?;
        self.publish_batch(self.progress.interim_outcome());
        Ok(mobile)
    }

    fn readiness(&mut self, request: &CaseRequest<'_>) -> Result<(), MeasurementFailure> {
        let remaining = self.adapter.measurement_remaining_at(self.started);
        let timeout = remaining.min(self.adapter.config.readiness_budget);
        let commands = self.check_result(commands::readiness(request, timeout))?;
        let rows = self.run_stage(&commands, Stage::Readiness, remaining)?;
        self.check_result(rows::readiness_ok(&rows))?;
        self.publish_batch(self.progress.interim_outcome());
        Ok(())
    }

    fn probe(&mut self, request: &CaseRequest<'_>, mobile: bool) -> Execution {
        let budget = self.adapter.measurement_remaining_at(self.started);
        let result = self.run_probe_stage(request, budget, mobile);
        let batch = self.progress.outcome();
        self.publish_batch(batch);
        match result {
            Ok(measurement) => Execution {
                batch,
                measured: Ok(measurement),
            },
            Err(failure) => {
                self.run.publish_failure(&failure);
                Execution {
                    batch,
                    measured: Err(failure),
                }
            }
        }
    }

    fn run_probe_stage(
        &mut self,
        request: &CaseRequest<'_>,
        budget: Duration,
        mobile: bool,
    ) -> Result<Measurement, MeasurementFailure> {
        let commands = self.check_result(commands::probe(request))?;
        let rows = self.run_stage(&commands, Stage::Probe, budget)?;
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
        budget: Duration,
    ) -> Result<Vec<Row>, MeasurementFailure> {
        self.reject_if_cancelled(stage)?;
        let input = self.check_result(batch_input(commands))?;
        let spec = self.process_spec(input, budget, stage);
        let span = tracing::info_span!(
            "agent_browser.batch",
            adapter_id = self.adapter.id,
            generation = self.lease.generation,
            phase = stage.name()
        );
        let _batch_span = span.enter();
        let output = match self.run_batched(&spec, stage) {
            Ok(output) => output,
            Err(failure) => {
                self.progress.mark_failed();
                self.run.publish_failure(&failure);
                return Err(failure);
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
        let failure = MeasurementFailure::Cancelled;
        record_stage_cancellation(self.adapter.id, self.lease.generation, stage.name());
        self.run.publish_failure(&failure);
        Err(failure)
    }

    fn process_spec(&self, input: Vec<u8>, budget: Duration, stage: Stage) -> ProcessSpec {
        ProcessSpec {
            program: self.adapter.config.executable.clone(),
            arguments: self.adapter.arguments(self.lease),
            environment: environment(self.lease),
            working_directory: Some(self.lease.base.clone()),
            stdin: input,
            deadline: budget,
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
    ) -> Result<ProcessOutput, MeasurementFailure> {
        let started = self.adapter.support.clock.now();
        match self.adapter.support.runner.run(spec) {
            Ok(output) => {
                let elapsed = self.elapsed_since(started);
                self.emit_completed(stage, output.status, elapsed);
                Ok(output)
            }
            Err(error) => {
                let elapsed = self.elapsed_since(started);
                self.emit_failure(stage, &error, elapsed);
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

    fn check_result<T>(
        &mut self,
        result: Result<T, MeasurementFailure>,
    ) -> Result<T, MeasurementFailure> {
        if let Err(failure) = &result {
            self.progress.mark_failed();
            self.run.publish_failure(failure);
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
            Err(failure) => return early(context.progress.outcome(), failure, run),
        };
        if let Err(failure) = context.readiness(request) {
            return early(context.progress.outcome(), failure, run);
        }
        context.probe(request, mobile)
    }
}

/// Publishes a stage failure on the run and shapes an early execution result.
fn early(batch: BatchOutcome, failure: MeasurementFailure, run: &CaseRun) -> Execution {
    run.update_batch(batch);
    run.publish_failure(&failure);
    Execution {
        batch,
        measured: Err(failure),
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

#[cfg(test)]
#[path = "execute_tests.rs"]
mod tests;
