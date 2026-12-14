//! The fixed agent-browser command vocabulary for one measurement batch.
//!
//! The batch opens a session, sets the requested viewport, navigates, waits for
//! readiness, and performs the read-only probe pass. Selectors and URLs are
//! passed as argv or fixed script constants; no command text is assembled from
//! untrusted input.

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
const TRANSFORM_SCRIPT: &str = concat!(
    "(function (selector) {",
    " let node = document.querySelector(selector);",
    " while (node) {",
    "  const style = getComputedStyle(node);",
    "  const transformed = style.transform && style.transform !== 'none'",
    "   ? style.transform : '';",
    "  const zoomed = style.zoom && style.zoom !== '1' ? 'zoom:' + style.zoom : '';",
    "  if (transformed || zoomed) { return transformed || zoomed; }",
    "  node = node.parentElement;",
    " }",
    " return 'none';",
    " })"
);

pub(super) fn build(
    request: &CaseRequest<'_>,
    readiness: Duration,
) -> Result<Vec<CommandArgs>, MeasurementFailure> {
    let viewport = request.viewport;
    let timeout = readiness.as_millis().to_string();
    let commands = vec![
        command(&["open"])?,
        command(&[
            "set",
            "viewport",
            &viewport.width().to_string(),
            &viewport.height().to_string(),
            &dpr_text(viewport.dpr()),
        ])?,
        command(&["navigate", request.scenario.url().as_str()])?,
        command(&[
            "wait",
            request.scenario.ready_selector().as_str(),
            "--state",
            "visible",
            "--timeout",
            &timeout,
        ])?,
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
    ];
    Ok(commands)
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
