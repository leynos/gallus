//! Bounded process execution for one measurement or cleanup batch.
//!
//! The adapter keeps its slot and quarantine policy in `mod.rs`; this module
//! owns command encoding, the process spec and the batch failure events.

use std::time::{Duration, Instant};

use super::{
    AgentBrowserAdapter,
    Lease,
    commands::{self, as_json},
    lease::environment,
    process::{ProcessOutput, ProcessSpec},
    protocol,
    rows,
    trace::{duration_millis, duration_millis_f64, failure_category},
};
use crate::case::{CaseRequest, Measurement, MeasurementFailure};

impl AgentBrowserAdapter {
    /// Runs the measurement batch, returning the observed exit code with the
    /// result.
    ///
    /// The exit is returned separately so it survives a failure: a batch that
    /// exited non-zero and then failed response processing still recorded that
    /// exit, and the caller's evidence keeps it rather than reporting `None`.
    pub(super) fn execute_at(
        &self,
        lease: &Lease,
        request: &CaseRequest<'_>,
        started: Instant,
    ) -> (Option<i32>, Result<Measurement, MeasurementFailure>) {
        let commands = match commands::build(request, self.config.readiness_budget) {
            Ok(commands) => commands,
            Err(failure) => return (None, Err(failure)),
        };
        let input = match batch_input(&commands) {
            Ok(input) => input,
            Err(failure) => return (None, Err(failure)),
        };
        let output = match self.run_batch(lease, input, self.measurement_remaining_at(started)) {
            Ok(output) => output,
            Err(failure) => return (None, Err(failure)),
        };
        let exit = output.status;
        let measured = protocol::parse(&output.stdout, &commands, exit, output.is_truncated)
            .map_err(|error| MeasurementFailure::Protocol(error.to_string()))
            .and_then(|rows| rows::measurement_from_rows(&rows, lease.evidence(exit)));
        (exit, measured)
    }

    fn run_batch(
        &self,
        lease: &Lease,
        input: Vec<u8>,
        budget: Duration,
    ) -> Result<ProcessOutput, MeasurementFailure> {
        let spec = ProcessSpec {
            program: self.config.executable.clone(),
            arguments: self.arguments(lease),
            environment: environment(lease),
            working_directory: Some(lease.base.clone()),
            stdin: input,
            deadline: budget,
        };
        let started = self.support.clock.now();
        let span = tracing::info_span!(
            "agent_browser.batch",
            adapter_id = self.id,
            generation = lease.generation
        );
        let _batch_span = span.enter();
        let output = self.run_bounded(&spec, lease.generation, started)?;
        let elapsed = self.support.clock.now().saturating_duration_since(started);
        emit_batch_completed(self.id, lease.generation, output.status, elapsed);
        Ok(output)
    }

    fn run_bounded(
        &self,
        spec: &ProcessSpec,
        generation: u64,
        started: Instant,
    ) -> Result<ProcessOutput, MeasurementFailure> {
        match self.support.runner.run(spec) {
            Ok(output) => Ok(output),
            Err(error) => {
                let elapsed = self.support.clock.now().saturating_duration_since(started);
                emit_batch_failure(self.id, generation, &error, elapsed);
                Err(error)
            }
        }
    }
}

fn batch_input(commands: &[protocol::CommandArgs]) -> Result<Vec<u8>, MeasurementFailure> {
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

fn emit_batch_completed(adapter_id: u64, generation: u64, status: Option<i32>, elapsed: Duration) {
    metrics::histogram!(
        "gallus.browser.batch.duration_ms",
        "phase" => "batch"
    )
    .record(duration_millis_f64(elapsed));
    tracing::debug!(
        adapter_id,
        generation,
        phase = "batch",
        elapsed_ms = duration_millis(elapsed),
        exit_status = ?status,
        "browser batch completed"
    );
}

fn emit_batch_failure(
    adapter_id: u64,
    generation: u64,
    error: &MeasurementFailure,
    elapsed: Duration,
) {
    tracing::warn!(
        adapter_id,
        generation,
        phase = "batch",
        category = failure_category(error),
        elapsed_ms = duration_millis(elapsed),
        "browser batch failed"
    );
}
