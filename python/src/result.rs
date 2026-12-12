//! The Python `CaseResult` class and its exception mapping.
//!
//! The wrapper reads the core `CaseResult` without adding policy: it exposes
//! the bounded verdict, measurement and session evidence, and raises the
//! exported exception classes for each core status. The native core remains
//! the owner of evaluation precedence and diagnostic text.

use gallus_core::case::{
    CaseReason,
    CaseResult as CoreResult,
    CaseStatus,
    ObservedViewport,
    Rect,
    Viewport,
};
use pyo3::{
    prelude::*,
    types::{PyDict, PyList},
};

use crate::{InconclusiveCheck, LayoutViolation, RunError};

/// One width check's bounded result.
#[pyclass(name = "CaseResult", module = "gallus", frozen)]
#[derive(Clone)]
pub struct CaseResult {
    pub(crate) inner: CoreResult,
}

#[pymethods]
impl CaseResult {
    /// The aggregate status.
    #[getter]
    fn status(&self) -> &'static str { self.inner.status().name() }

    /// The fixture identifier.
    #[getter]
    fn fixture_id(&self) -> String { self.inner.scenario().fixture_id.clone() }

    /// The application revision.
    #[getter]
    fn app_revision(&self) -> String { self.inner.scenario().app_revision.clone() }

    /// The served URL.
    #[getter]
    fn url(&self) -> String { self.inner.scenario().url.clone() }

    /// The requested viewport.
    #[getter]
    fn requested_viewport(&self, py: Python<'_>) -> PyResult<Py<PyDict>> {
        viewport_dict(py, self.inner.requested_viewport())
    }

    /// The observed viewport, when one was established.
    #[getter]
    fn observed_viewport(&self, py: Python<'_>) -> PyResult<Option<Py<PyDict>>> {
        self.inner
            .observed_viewport()
            .map(|viewport| observed_dict(py, viewport))
            .transpose()
    }

    /// The one-based line of the width rule.
    #[getter]
    fn rule_line(&self) -> u32 { self.inner.rule_line() }

    /// The half-open byte span of the width rule.
    #[getter]
    fn rule_span(&self) -> (usize, usize) {
        let span = self.inner.rule_span();
        (span.start(), span.end())
    }

    /// The object name.
    #[getter]
    fn object(&self) -> String { self.inner.object().to_owned() }

    /// The selector.
    #[getter]
    fn selector(&self) -> String { self.inner.selector().to_owned() }

    /// The expected inclusive range.
    #[getter]
    fn expected(&self, py: Python<'_>) -> PyResult<Py<PyDict>> {
        let range = self.inner.expected();
        let dict = PyDict::new(py);
        dict.set_item("lower", range.lower().get())?;
        dict.set_item("upper", range.upper().get())?;
        dict.set_item("inclusive", true)?;
        Ok(dict.unbind())
    }

    /// The measured integer width in CSS pixels.
    #[getter]
    fn measured_pixels(&self) -> Option<u32> { self.inner.measured() }

    /// The raw subpixel width.
    #[getter]
    fn raw_width(&self) -> Option<f64> { self.inner.raw_width() }

    /// The observed integer rectangle.
    #[getter]
    fn observed_rect(&self, py: Python<'_>) -> PyResult<Option<Py<PyDict>>> {
        self.inner
            .observed_rect()
            .map(|rect| rect_dict(py, rect))
            .transpose()
    }

    /// The number of matching elements.
    #[getter]
    fn selection_count(&self) -> u64 { self.inner.selection_count() }

    /// Whether the object is present.
    #[getter]
    fn present(&self) -> bool { self.inner.present() }

    /// Whether the object is displayed.
    #[getter]
    fn displayed(&self) -> bool { self.inner.displayed() }

    /// The stable reason name.
    #[getter]
    fn reason(&self) -> &'static str { self.inner.reason().name() }

    /// The positive violation distance.
    #[getter]
    fn distance(&self) -> Option<u32> { self.inner.reason().distance() }

    /// The reason detail.
    #[getter]
    fn detail(&self) -> Option<String> { self.inner.reason().detail().map(str::to_owned) }

    /// Retained subordinate reasons.
    #[getter]
    fn subordinate(&self, py: Python<'_>) -> PyResult<Py<PyList>> {
        let list = PyList::empty(py);
        for reason in self.inner.subordinate() {
            list.append(reason_dict(py, reason)?)?;
        }
        Ok(list.unbind())
    }

    /// The owned session evidence.
    #[getter]
    fn evidence(&self, py: Python<'_>) -> PyResult<Option<Py<PyDict>>> {
        self.inner
            .evidence()
            .map(|evidence| evidence_dict(py, evidence))
            .transpose()
    }

    /// The observed storage sentinel.
    #[getter]
    fn storage_sentinel(&self) -> Option<String> {
        self.inner.storage_sentinel().map(str::to_owned)
    }

    /// Raises the typed exception for a non-passing result.
    fn assert_passed(&self, py: Python<'_>) -> PyResult<()> {
        match self.inner.status() {
            CaseStatus::Passed => Ok(()),
            CaseStatus::Failed => Err(self.raise(py, LayoutViolation::new_err(self.message()))),
            CaseStatus::Inconclusive => {
                Err(self.raise(py, InconclusiveCheck::new_err(self.message())))
            }
            CaseStatus::Error => Err(self.raise(py, RunError::new_err(self.message()))),
        }
    }

    /// A readable summary.
    fn __repr__(&self) -> String { self.message() }
}

impl CaseResult {
    fn message(&self) -> String {
        let range = self.inner.expected();
        format!(
            "width check {}: {} (expected {}..={}, measured {:?}, line {})",
            self.inner.status().name(),
            self.inner.reason().name(),
            range.lower().get(),
            range.upper().get(),
            self.inner.measured(),
            self.inner.rule_line()
        )
    }

    fn raise(&self, py: Python<'_>, error: PyErr) -> PyErr {
        if let Ok(result) = Py::new(py, self.clone()) {
            drop(error.value(py).setattr("result", result));
        }
        error
    }
}

fn viewport_dict(py: Python<'_>, viewport: Viewport) -> PyResult<Py<PyDict>> {
    let dict = PyDict::new(py);
    dict.set_item("width", viewport.width())?;
    dict.set_item("height", viewport.height())?;
    dict.set_item("dpr", viewport.dpr().get())?;
    Ok(dict.unbind())
}

fn observed_dict(py: Python<'_>, viewport: ObservedViewport) -> PyResult<Py<PyDict>> {
    let dict = PyDict::new(py);
    dict.set_item("width", viewport.width)?;
    dict.set_item("height", viewport.height)?;
    dict.set_item("dpr", viewport.dpr)?;
    dict.set_item("scroll_x", viewport.scroll_x)?;
    dict.set_item("scroll_y", viewport.scroll_y)?;
    dict.set_item("client_width", viewport.client_width)?;
    dict.set_item("client_height", viewport.client_height)?;
    dict.set_item("mobile", viewport.mobile)?;
    Ok(dict.unbind())
}

fn rect_dict(py: Python<'_>, rect: Rect) -> PyResult<Py<PyDict>> {
    let dict = PyDict::new(py);
    dict.set_item("left", rect.left)?;
    dict.set_item("top", rect.top)?;
    dict.set_item("width", rect.width)?;
    dict.set_item("height", rect.height)?;
    Ok(dict.unbind())
}

fn reason_dict(py: Python<'_>, reason: &CaseReason) -> PyResult<Py<PyDict>> {
    let dict = PyDict::new(py);
    dict.set_item("reason", reason.name())?;
    dict.set_item("distance", reason.distance())?;
    dict.set_item("detail", reason.detail())?;
    Ok(dict.unbind())
}

fn evidence_dict(
    py: Python<'_>,
    evidence: &gallus_core::case::SessionEvidence,
) -> PyResult<Py<PyDict>> {
    let dict = PyDict::new(py);
    dict.set_item("session", &evidence.session)?;
    dict.set_item("namespace", &evidence.namespace)?;
    dict.set_item("generation", evidence.generation)?;
    dict.set_item("batch_exit", evidence.batch_exit)?;
    Ok(dict.unbind())
}
