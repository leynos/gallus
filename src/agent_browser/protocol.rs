//! Strict parsing of the agent-browser batch protocol.
//!
//! The adapter sends one array of argument arrays on standard input and reads
//! one JSON array of rows. Every row must echo the command it answers, in
//! request order; a short row set is accepted only when the batch failed, and
//! an exit status that contradicts the rows is a protocol violation. Parsing
//! never guesses a missing value and never accepts a response for a different
//! command.

use serde_json::Value;
use thiserror::Error;

/// The largest accepted batch request or response in bytes.
pub(crate) const MAX_BATCH_BYTES: usize = 64 * 1024;

/// One command as an argument vector.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct CommandArgs(Vec<String>);

impl CommandArgs {
    /// Builds a command, refusing NUL bytes and empty argument vectors.
    pub(crate) fn new(arguments: impl IntoIterator<Item = String>) -> Result<Self, ProtocolError> {
        let collected: Vec<String> = arguments.into_iter().collect();
        if collected.is_empty() {
            return Err(ProtocolError::InvalidCommand("empty command".to_owned()));
        }
        if collected.iter().any(|argument| argument.contains('\0')) {
            return Err(ProtocolError::InvalidCommand(
                "an argument contains a NUL byte".to_owned(),
            ));
        }
        Ok(Self(collected))
    }

    /// Returns the arguments.
    pub(crate) fn as_slice(&self) -> &[String] { &self.0 }
}

/// Why a response could not be trusted.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub(crate) enum ProtocolError {
    /// A command could not be represented safely.
    #[error("invalid command: {0}")]
    InvalidCommand(String),
    /// The request or response exceeded its byte cap.
    #[error("the batch document exceeds its {0} byte cap")]
    Oversized(usize),
    /// The response was not valid UTF-8 JSON in the expected shape.
    #[error("malformed batch response: {0}")]
    Malformed(String),
    /// A row answered a different command or arrived out of order.
    #[error("batch row {index} answered a different command")]
    OutOfOrder {
        /// The zero-based row index.
        index: usize,
    },
    /// The rows did not cover the request and the batch did not report failure.
    #[error("the batch returned {found} rows for {expected} commands without a failure")]
    Partial {
        /// The received row count.
        found: usize,
        /// The requested command count.
        expected: usize,
    },
    /// The exit status contradicted the row results.
    #[error("the batch exit status {exit:?} contradicts its rows")]
    InconsistentExit {
        /// The observed exit status.
        exit: Option<i32>,
    },
}

/// One batch row.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Row {
    command: Vec<String>,
    success: bool,
    result: Value,
    error: Option<String>,
}

impl Row {
    /// Returns the echoed command.
    pub(crate) fn command(&self) -> &[String] { &self.command }

    /// Reports whether the command succeeded.
    pub(crate) const fn is_success(&self) -> bool { self.success }

    /// Returns the error text, when the command failed.
    pub(crate) fn error(&self) -> Option<&str> { self.error.as_deref() }

    /// Returns the raw result value.
    pub(crate) const fn result(&self) -> &Value { &self.result }

    /// Reads an integer field from the result object.
    pub(crate) fn integer(&self, field: &str) -> Result<i64, ProtocolError> {
        self.result
            .get(field)
            .and_then(Value::as_i64)
            .ok_or_else(|| ProtocolError::Malformed(format!("row result has no integer {field}")))
    }

    /// Reads a numeric field from the result object.
    pub(crate) fn number(&self, field: &str) -> Result<f64, ProtocolError> {
        self.result
            .get(field)
            .and_then(Value::as_f64)
            .ok_or_else(|| ProtocolError::Malformed(format!("row result has no number {field}")))
    }

    /// Reads a boolean field from the result object.
    pub(crate) fn boolean(&self, field: &str) -> Result<bool, ProtocolError> {
        self.result
            .get(field)
            .and_then(Value::as_bool)
            .ok_or_else(|| ProtocolError::Malformed(format!("row result has no boolean {field}")))
    }

    /// Reads the `result` field as a required string.
    pub(crate) fn eval_string(&self) -> Result<String, ProtocolError> {
        self.result
            .get("result")
            .and_then(Value::as_str)
            .map(str::to_owned)
            .ok_or_else(|| ProtocolError::Malformed("eval result is not a string".to_owned()))
    }

    /// Reads the `result` field as an optional string.
    pub(crate) fn optional_string(&self) -> Result<Option<String>, ProtocolError> {
        match self.result.get("result") {
            Some(Value::Null) => Ok(None),
            Some(Value::String(value)) => Ok(Some(value.clone())),
            Some(_) => Err(ProtocolError::Malformed(
                "eval result is not a string or null".to_owned(),
            )),
            None => Err(ProtocolError::Malformed("eval result is absent".to_owned())),
        }
    }
}

/// Parses the batch response against the commands that were sent.
pub(crate) fn parse(
    stdout: &[u8],
    expected: &[CommandArgs],
    exit: Option<i32>,
    is_truncated: bool,
) -> Result<Vec<Row>, ProtocolError> {
    if is_truncated || stdout.len() > MAX_BATCH_BYTES {
        return Err(ProtocolError::Oversized(MAX_BATCH_BYTES));
    }
    let text = std::str::from_utf8(stdout)
        .map_err(|error| ProtocolError::Malformed(format!("response is not UTF-8: {error}")))?;
    let document: Value = serde_json::from_str(text)
        .map_err(|error| ProtocolError::Malformed(format!("response is not JSON: {error}")))?;
    let values = document
        .as_array()
        .ok_or_else(|| ProtocolError::Malformed("response is not an array".to_owned()))?;
    if values.len() > expected.len() {
        return Err(ProtocolError::Malformed(
            "response has more rows than commands".to_owned(),
        ));
    }
    let mut rows = Vec::with_capacity(values.len());
    for (index, value) in values.iter().enumerate() {
        rows.push(parse_row(index, value, expected)?);
    }
    validate_exit(&rows, expected.len(), exit)?;
    Ok(rows)
}

fn validate_exit(rows: &[Row], expected: usize, exit: Option<i32>) -> Result<(), ProtocolError> {
    match exit {
        Some(0) => require_complete_success(rows, expected, exit),
        Some(_) => require_failed_row(rows, exit),
        None => Err(ProtocolError::InconsistentExit { exit }),
    }
}

fn require_complete_success(
    rows: &[Row],
    expected: usize,
    exit: Option<i32>,
) -> Result<(), ProtocolError> {
    if rows.len() != expected {
        return Err(ProtocolError::Partial {
            found: rows.len(),
            expected,
        });
    }
    if rows.iter().all(Row::is_success) {
        Ok(())
    } else {
        Err(ProtocolError::InconsistentExit { exit })
    }
}

fn require_failed_row(rows: &[Row], exit: Option<i32>) -> Result<(), ProtocolError> {
    if rows.iter().all(Row::is_success) {
        Err(ProtocolError::InconsistentExit { exit })
    } else {
        Ok(())
    }
}

fn parse_row(index: usize, value: &Value, expected: &[CommandArgs]) -> Result<Row, ProtocolError> {
    let object = value
        .as_object()
        .ok_or_else(|| ProtocolError::Malformed(format!("row {index} is not an object")))?;
    let command_values = object
        .get("command")
        .and_then(Value::as_array)
        .ok_or_else(|| ProtocolError::Malformed(format!("row {index} has no command array")))?;
    let command: Vec<String> = command_values
        .iter()
        .map(|argument| {
            argument.as_str().map(str::to_owned).ok_or_else(|| {
                ProtocolError::Malformed(format!("row {index} has a non-string argument"))
            })
        })
        .collect::<Result<_, _>>()?;
    let Some(expected_command) = expected.get(index) else {
        return Err(ProtocolError::Malformed(format!(
            "row {index} has no requested command"
        )));
    };
    if command != expected_command.as_slice() {
        return Err(ProtocolError::OutOfOrder { index });
    }
    let success = object
        .get("success")
        .and_then(Value::as_bool)
        .ok_or_else(|| ProtocolError::Malformed(format!("row {index} has no success flag")))?;
    let result = object.get("result").cloned().unwrap_or(Value::Null);
    let error = match object.get("error") {
        None | Some(Value::Null) => None,
        Some(Value::String(text)) => Some(text.clone()),
        Some(_) => {
            return Err(ProtocolError::Malformed(format!(
                "row {index} has a non-string error"
            )));
        }
    };
    Ok(Row {
        command,
        success,
        result,
        error,
    })
}

#[cfg(test)]
mod width_protocol {
    //! Protocol tests for short, reordered, contradictory, and oversized
    //! responses.

    use super::{CommandArgs, MAX_BATCH_BYTES, ProtocolError, parse};

    fn command(parts: &[&str]) -> CommandArgs {
        CommandArgs::new(parts.iter().map(|part| (*part).to_owned()))
            .expect("the test command should be valid")
    }

    fn response(command: &CommandArgs, success: bool) -> String {
        format!(
            "{{\"command\":{},\"success\":{success},\"result\":{{}},\"error\":null}}",
            serde_json::to_string(command.as_slice()).expect("the command encodes")
        )
    }

    #[test]
    fn a_short_success_response_is_partial() {
        let commands = [command(&["open"]), command(&["close"])];
        let stdout = format!("[{}]", response(&commands[0], true));
        assert_eq!(
            parse(stdout.as_bytes(), &commands, Some(0), false),
            Err(ProtocolError::Partial {
                found: 1,
                expected: 2
            }),
            "a successful batch must answer every command"
        );
    }

    #[test]
    fn a_reordered_row_is_rejected() {
        let commands = [command(&["open"]), command(&["close"])];
        let stdout = format!(
            "[{},{}]",
            response(&commands[1], true),
            response(&commands[0], true)
        );
        assert!(
            matches!(
                parse(stdout.as_bytes(), &commands, Some(0), false),
                Err(ProtocolError::OutOfOrder { index: 0, .. })
            ),
            "a row must answer its own command"
        );
    }

    #[test]
    fn a_nonzero_exit_with_success_rows_is_contradictory() {
        let commands = [command(&["open"]), command(&["close"])];
        let stdout = format!(
            "[{},{}]",
            response(&commands[0], true),
            response(&commands[1], true)
        );
        assert_eq!(
            parse(stdout.as_bytes(), &commands, Some(1), false),
            Err(ProtocolError::InconsistentExit { exit: Some(1) }),
            "a failing exit must be reflected in a row"
        );
    }

    #[test]
    fn an_oversized_response_is_rejected() {
        let commands = [command(&["open"])];
        assert_eq!(
            parse(&vec![b' '; MAX_BATCH_BYTES + 1], &commands, Some(0), false),
            Err(ProtocolError::Oversized(MAX_BATCH_BYTES)),
            "a response above the cap is not evidence"
        );
    }
}

#[cfg(test)]
mod width_protocol_exit {
    //! Exit-status checks for failed or signalled frames.

    use super::{CommandArgs, ProtocolError, parse};

    fn command(parts: &[&str]) -> CommandArgs {
        CommandArgs::new(parts.iter().map(|part| (*part).to_owned()))
            .expect("the test command should be valid")
    }

    fn row(command: &CommandArgs, success: bool) -> String {
        format!(
            "{{\"command\":{},\"success\":{success},\"result\":{{}},\"error\":null}}",
            serde_json::to_string(command.as_slice()).expect("the command encodes")
        )
    }

    #[test]
    fn a_success_exit_with_a_failed_row_is_contradictory() {
        let commands = [command(&["open"]), command(&["get", "box", "#checkout"])];
        let stdout = format!("[{},{}]", row(&commands[0], true), row(&commands[1], false));
        assert_eq!(
            parse(stdout.as_bytes(), &commands, Some(0), false),
            Err(ProtocolError::InconsistentExit { exit: Some(0) }),
            "exit zero must mean every row succeeded"
        );
    }

    #[test]
    fn a_signalled_exit_is_contradictory() {
        let commands = [command(&["open"])];
        let stdout = format!("[{}]", row(&commands[0], false));
        assert_eq!(
            parse(stdout.as_bytes(), &commands, None, false),
            Err(ProtocolError::InconsistentExit { exit: None }),
            "a signalled child cannot supply a batch verdict"
        );
    }
}
