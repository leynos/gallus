//! The Python `Contract` class and contract error mapping.
//!
//! Construction delegates to the native `galen-core-v1` compiler and attaches
//! the located line and span to the exported `InvalidContract` or
//! `UnsupportedFeature` exception, so Python callers see the same admission
//! boundary as Rust callers.

use gallus_core::contract::{Contract as CoreContract, ContractError};
use pyo3::{prelude::*, types::PyType};

use crate::{InvalidContract, UnsupportedFeature, attach_location};

/// A compiled `galen-core-v1` width contract.
#[pyclass(name = "Contract", module = "gallus", frozen)]
#[derive(Clone)]
pub struct Contract {
    pub(crate) inner: CoreContract,
}

#[pymethods]
impl Contract {
    /// Compiles a contract source under the named profile.
    #[classmethod]
    #[pyo3(signature = (source, profile = "galen-core-v1"))]
    fn from_galen(_class: &Bound<'_, PyType>, source: &str, profile: &str) -> PyResult<Self> {
        CoreContract::from_galen(source, profile)
            .map(|inner| Self { inner })
            .map_err(contract_error)
    }

    /// The object name.
    #[getter]
    fn object(&self) -> String { self.inner.object().as_str().to_owned() }

    /// The section name.
    #[getter]
    fn section(&self) -> String { self.inner.section().as_str().to_owned() }

    /// The CSS id selector.
    #[getter]
    fn selector(&self) -> String { self.inner.selector().as_str().to_owned() }

    /// The inclusive lower bound in CSS pixels.
    #[getter]
    fn lower(&self) -> u32 { self.inner.width().lower().get() }

    /// The inclusive upper bound in CSS pixels.
    #[getter]
    fn upper(&self) -> u32 { self.inner.width().upper().get() }

    /// The one-based line of the width rule.
    #[getter]
    fn rule_line(&self) -> u32 { self.inner.rule_line() }

    /// The half-open byte span of the width rule.
    #[getter]
    fn rule_span(&self) -> (usize, usize) {
        let span = self.inner.rule_span();
        (span.start(), span.end())
    }
}

fn contract_error(error: ContractError) -> PyErr {
    let wrapped = match &error {
        ContractError::UnsupportedFeature { .. } | ContractError::ReversedBounds { .. } => {
            UnsupportedFeature::new_err(error.to_string())
        }
        _ => InvalidContract::new_err(error.to_string()),
    };
    attach_location(
        wrapped,
        error.line(),
        error.span().map(|span| (span.start(), span.end())),
    )
}
