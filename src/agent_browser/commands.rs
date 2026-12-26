//! The fixed agent-browser command vocabulary for one measurement.
//!
//! The measurement runs as three batches on one leased session: setup opens
//! the session, sets the requested viewport, and navigates; readiness is a
//! single `wait` invocation so its start is observable and cancellation can
//! stop it promptly; the probe pass is the read-only measurement sequence.
//! Selectors and URLs are passed as argv or fixed script constants; no command
//! text is assembled from untrusted input.

use std::time::Duration;

use super::protocol::CommandArgs;
use crate::case::{CaseRequest, Dpr, MeasurementFailure};

const VIEWPORT_SCRIPT: &str =
    "[window.innerWidth, window.innerHeight, window.devicePixelRatio, window.scrollX, \
     window.scrollY, document.documentElement.clientWidth, document.documentElement.clientHeight]";
const TWO_FRAMES_SCRIPT: &str = "(async () => { await new Promise((resolve) => \
                                 requestAnimationFrame(resolve)); await new Promise((resolve) => \
                                 requestAnimationFrame(resolve)); return true; })()";
const STORAGE_SCRIPT: &str = "localStorage.getItem('gallus-sentinel')";
/// A transformed element or ancestor is outside this profile.
///
/// The independent `scale`, `rotate` and `translate` properties compose with
/// `transform` and can change the measured rectangle while `transform` itself
/// reads `none`, so each must be rejected when it is not its identity value.
const TRANSFORM_SCRIPT: &str = concat!(
    "(function (selector) {",
    " let node = document.querySelector(selector);",
    " while (node) {",
    "  const style = getComputedStyle(node);",
    "  const transformed = style.transform && style.transform !== 'none'",
    "   ? style.transform : '';",
    "  const zoomed = style.zoom && style.zoom !== '1' ? 'zoom:' + style.zoom : '';",
    "  const scaled = style.scale && style.scale !== 'none' ? 'scale:' + style.scale : '';",
    "  const rotated = style.rotate && style.rotate !== 'none' ? 'rotate:' + style.rotate : '';",
    "  const translated = style.translate && style.translate !== 'none'",
    "   ? 'translate:' + style.translate : '';",
    "  const individual = scaled || rotated || translated;",
    "  if (transformed || zoomed || individual) {",
    "   return transformed || zoomed || individual;",
    "  }",
    "  node = node.parentElement;",
    " }",
    " return 'none';",
    " })"
);

/// The setup commands: open the owned session, establish the viewport, and
/// navigate to the scenario URL.
pub(super) fn setup(request: &CaseRequest<'_>) -> Result<Vec<CommandArgs>, MeasurementFailure> {
    let viewport = request.viewport;
    Ok(vec![
        command(&["open"])?,
        command(&[
            "set",
            "viewport",
            &viewport.width().to_string(),
            &viewport.height().to_string(),
            &dpr_text(viewport.dpr()),
        ])?,
        command(&["navigate", request.scenario.url().as_str()])?,
    ])
}

/// The single readiness command, with its wait capped by `timeout`.
pub(super) fn readiness(
    request: &CaseRequest<'_>,
    timeout: Duration,
) -> Result<Vec<CommandArgs>, MeasurementFailure> {
    let timeout_ms = timeout.as_millis().to_string();
    Ok(vec![command(&[
        "wait",
        request.scenario.ready_selector().as_str(),
        "--state",
        "visible",
        "--timeout",
        &timeout_ms,
    ])?])
}

/// The read-only probe commands that measure selection, geometry, viewport and
/// storage sentinel across two stable frames.
pub(super) fn probe(request: &CaseRequest<'_>) -> Result<Vec<CommandArgs>, MeasurementFailure> {
    Ok(vec![
        command(&["eval", VIEWPORT_SCRIPT])?,
        command(&["get", "count", request.contract.selector().as_str()])?,
        command(&["is", "visible", request.contract.selector().as_str()])?,
        command(&["get", "box", request.contract.selector().as_str()])?,
        command(&["eval", TWO_FRAMES_SCRIPT])?,
        command(&["get", "box", request.contract.selector().as_str()])?,
        command(&["eval", VIEWPORT_SCRIPT])?,
        command(&[
            "eval",
            &format!(
                "({TRANSFORM_SCRIPT})({})",
                serde_json::Value::from(request.contract.selector().as_str())
            ),
        ])?,
        command(&["eval", STORAGE_SCRIPT])?,
    ])
}

pub(super) fn as_json(commands: &[CommandArgs]) -> Vec<Vec<String>> {
    commands
        .iter()
        .map(|command| command.as_slice().to_vec())
        .collect()
}

fn command(arguments: &[&str]) -> Result<CommandArgs, MeasurementFailure> {
    CommandArgs::new(arguments.iter().map(|argument| (*argument).to_owned()))
        .map_err(|error| MeasurementFailure::Protocol(error.to_string()))
}

fn dpr_text(dpr: Dpr) -> String { dpr.to_string() }
