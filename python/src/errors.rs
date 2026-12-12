//! Readable diagnostics and exception mapping for Python results.
//!
//! `CaseResult` stays a data accessor in `result.rs`; this module owns the
//! human-readable rendering and the choice of exported exception class.

use gallus_core::case::CaseStatus;
use pyo3::prelude::*;

use crate::{InconclusiveCheck, LayoutViolation, RunError, result::CaseResult};

pub(crate) fn assert_passed(py: Python<'_>, result: &CaseResult) -> PyResult<()> {
    match result.inner.status() {
        CaseStatus::Passed => Ok(()),
        CaseStatus::Failed => Err(raise(py, result, LayoutViolation::new_err(message(result)))),
        CaseStatus::Inconclusive => Err(raise(
            py,
            result,
            InconclusiveCheck::new_err(message(result)),
        )),
        CaseStatus::Error => Err(raise(py, result, RunError::new_err(message(result)))),
    }
}

pub(crate) fn message(result: &CaseResult) -> String {
    let inner = &result.inner;
    let range = inner.expected();
    format!(
        "width check {}: {} (expected {}..={}, measured {:?}, line {})",
        inner.status().name(),
        inner.reason().name(),
        range.lower().get(),
        range.upper().get(),
        inner.measured(),
        inner.rule_line()
    )
}

fn raise(py: Python<'_>, result: &CaseResult, error: PyErr) -> PyErr {
    if let Ok(value) = Py::new(py, result.clone()) {
        drop(error.value(py).setattr("result", value));
    }
    error
}
