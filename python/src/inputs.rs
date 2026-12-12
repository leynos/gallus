//! The Python `Scenario` and `Viewport` configuration classes.
//!
//! Both wrappers validate through the core input constructors at construction
//! time and return `ConfigurationError` before any browser or process starts.
//! They carry only the validated core values into `pool.rs`.

use gallus_core::case::{Dpr, Scenario as CoreScenario, Selector, Url, Viewport as CoreViewport};
use pyo3::prelude::*;

use crate::ConfigurationError;

/// A validated scenario.
#[pyclass(name = "Scenario", module = "gallus", frozen)]
#[derive(Clone)]
pub struct Scenario {
    pub(crate) inner: CoreScenario,
}

#[pymethods]
impl Scenario {
    /// Builds a scenario from its served URL and readiness marker.
    #[new]
    #[pyo3(signature = (url, ready_selector, fixture_id, app_revision))]
    fn new(
        url: &str,
        ready_selector: &str,
        fixture_id: &str,
        app_revision: &str,
    ) -> PyResult<Self> {
        let url = Url::new(url).ok_or_else(|| {
            ConfigurationError::new_err(
                "url must be an absolute HTTP(S) URL without user information",
            )
        })?;
        let ready_selector = Selector::new(ready_selector)
            .ok_or_else(|| ConfigurationError::new_err("ready_selector is not admitted"))?;
        CoreScenario::new(url, ready_selector, fixture_id, app_revision)
            .map(|inner| Self { inner })
            .ok_or_else(|| {
                ConfigurationError::new_err(
                    "fixture_id and app_revision must be non-empty and bounded",
                )
            })
    }

    /// The served URL.
    #[getter]
    fn url(&self) -> String { self.inner.url().as_str().to_owned() }

    /// The readiness selector.
    #[getter]
    fn ready_selector(&self) -> String { self.inner.ready_selector().as_str().to_owned() }

    /// The fixture identifier.
    #[getter]
    fn fixture_id(&self) -> String { self.inner.fixture_id().to_owned() }

    /// The application revision.
    #[getter]
    fn app_revision(&self) -> String { self.inner.app_revision().to_owned() }
}

/// A requested layout viewport.
#[pyclass(name = "Viewport", module = "gallus", frozen)]
#[derive(Clone, Copy)]
pub struct Viewport {
    pub(crate) inner: CoreViewport,
}

#[pymethods]
impl Viewport {
    /// Builds a positive bounded viewport with a finite scale.
    #[new]
    #[pyo3(signature = (width, height, dpr = 1.0))]
    fn new(width: u32, height: u32, dpr: f64) -> PyResult<Self> {
        let dpr = Dpr::new(dpr)
            .ok_or_else(|| ConfigurationError::new_err("dpr must be finite and in (0, 8]"))?;
        CoreViewport::new(width, height, dpr)
            .map(|inner| Self { inner })
            .ok_or_else(|| ConfigurationError::new_err("width and height must be in 1..=16384"))
    }

    /// The layout width.
    #[getter]
    fn width(&self) -> u32 { self.inner.width() }

    /// The layout height.
    #[getter]
    fn height(&self) -> u32 { self.inner.height() }

    /// The device pixel ratio.
    #[getter]
    fn dpr(&self) -> f64 { self.inner.dpr().get() }

    /// A readable summary.
    fn __repr__(&self) -> String {
        format!(
            "Viewport(width={}, height={}, dpr={})",
            self.inner.width(),
            self.inner.height(),
            self.inner.dpr()
        )
    }
}
