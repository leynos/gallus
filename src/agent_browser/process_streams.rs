//! Detached standard-stream workers for the bounded subprocess runner.
//!
//! The input writer reports whether it handed the whole request to the child,
//! so the runner can emit its start event only after confirmed handoff. Both
//! output readers drain at most the configured stream cap and send one result
//! to the collector. The start event lives here so emission stays beside the
//! handoff signal that authorizes it.

use std::{
    io::{Read, Write as _},
    process::Child,
    sync::mpsc,
    thread,
};

use super::process::{STREAM_LIMIT, StartedEvent};
use crate::case::MeasurementFailure;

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

/// Starts a detached writer, returning the channel that reports handoff.
pub(super) fn start_writer(
    child: &mut Child,
    input: Vec<u8>,
) -> Result<mpsc::Receiver<bool>, MeasurementFailure> {
    let mut stdin = child
        .stdin
        .take()
        .ok_or_else(|| MeasurementFailure::Transport("standard input is unavailable".to_owned()))?;
    let (sender, receiver) = mpsc::channel();
    // The writer is detached: the child's exit closes the read end, so a
    // blocked write fails rather than trapping the adapter in a join. The
    // completion signal lets the runner emit the start event only after the
    // input has actually been handed off.
    spawn_worker(
        move || {
            let handed_off = stdin.write_all(&input).is_ok();
            drop(stdin);
            if sender.send(handed_off).is_err() {
                // The runner stopped waiting after a setup failure or cancel.
            }
        },
        "standard input",
    )?;
    Ok(receiver)
}

/// Starts the input writer and both output readers under one result.
pub(super) fn start_streams(
    child: &mut Child,
    input: Vec<u8>,
    sender: mpsc::Sender<(bool, Vec<u8>, bool)>,
) -> Result<mpsc::Receiver<bool>, MeasurementFailure> {
    let handoff = start_writer(child, input)?;
    start_reader(child, false, sender.clone())?;
    start_reader(child, true, sender)?;
    Ok(handoff)
}

/// Starts a detached reader for one child output stream.
pub(super) fn start_reader(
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
            if sender.send((is_stderr, bytes, truncated)).is_err() {
                // The runner already abandoned collection for this stream.
            }
        },
        stream,
    )
}

/// Reads one stream up to the configured cap, reporting whether it truncated.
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

/// Emits the structured start event after the child, its pipes, and its input
/// handoff are all live.
pub(super) fn emit_started(maybe_event: Option<StartedEvent>) {
    let Some(event) = maybe_event else {
        return;
    };
    tracing::info!(
        adapter_id = event.adapter_id,
        generation = event.generation,
        phase = event.stage,
        "browser batch started"
    );
}
