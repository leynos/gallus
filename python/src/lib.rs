//! Python bindings for the Gallus width check.
//!
//! The extension exposes owned, immutable configuration and bounded result
//! objects. Long native work releases the interpreter, and typed failures are
//! mapped to a small exception hierarchy at this boundary. No Java, browser
//! handle, process handle, or JSON type crosses into Python.

use pyo3::{exceptions::PyException, prelude::*};

mod cancellation;
mod clock;
mod contract;
mod inputs;
mod paths;
mod pool;
mod pool_runs;
mod pool_state;
mod result;
mod scratch;

pub use contract::Contract;
pub use inputs::{Scenario, Viewport};
pub use pool::BrowserViewPool;
pub use result::CaseResult;

mod errors;
mod exceptions {
    //! The Python exception hierarchy raised at the binding boundary.
    //!
    //! Each type maps one core failure class: a confirmed layout violation, an
    //! inconclusive check, an execution error, a cancellation, an unsupported
    //! feature, and the two pre-flight value errors. Creating them here keeps the
    //! native error names stable for Python callers.

    use pyo3::create_exception;

    use super::PyException;

    create_exception!(gallus, LayoutViolation, PyException);
    create_exception!(gallus, InconclusiveCheck, PyException);
    create_exception!(gallus, RunError, PyException);
    create_exception!(gallus, RunCancelled, pyo3::exceptions::PyKeyboardInterrupt);
    create_exception!(gallus, UnsupportedFeature, PyException);
    create_exception!(gallus, InvalidContract, pyo3::exceptions::PyValueError);
    create_exception!(gallus, ConfigurationError, pyo3::exceptions::PyValueError);
}

pub(crate) use exceptions::{
    ConfigurationError,
    InconclusiveCheck,
    InvalidContract,
    LayoutViolation,
    RunCancelled,
    RunError,
    UnsupportedFeature,
};

/// Attaches a line and byte span to a contract exception value.
pub(crate) fn attach_location(
    error: PyErr,
    line: Option<u32>,
    span: Option<(usize, usize)>,
) -> PyErr {
    Python::attach(|py| {
        let value = error.value(py);
        match line {
            Some(line) => drop(value.setattr("line", line)),
            None => drop(value.setattr("line", py.None())),
        }
        match span {
            Some((start, end)) => drop(value.setattr("span", (start, end))),
            None => drop(value.setattr("span", py.None())),
        }
    });
    error
}

#[pymodule]
fn gallus(module: &Bound<'_, PyModule>) -> PyResult<()> {
    module.add_class::<Contract>()?;
    module.add_class::<Scenario>()?;
    module.add_class::<Viewport>()?;
    module.add_class::<BrowserViewPool>()?;
    module.add_class::<CaseResult>()?;
    module.add(
        "LayoutViolation",
        module.py().get_type::<exceptions::LayoutViolation>(),
    )?;
    module.add(
        "InconclusiveCheck",
        module.py().get_type::<exceptions::InconclusiveCheck>(),
    )?;
    module.add("RunError", module.py().get_type::<exceptions::RunError>())?;
    module.add(
        "RunCancelled",
        module.py().get_type::<exceptions::RunCancelled>(),
    )?;
    module.add(
        "UnsupportedFeature",
        module.py().get_type::<exceptions::UnsupportedFeature>(),
    )?;
    module.add(
        "InvalidContract",
        module.py().get_type::<exceptions::InvalidContract>(),
    )?;
    module.add(
        "ConfigurationError",
        module.py().get_type::<exceptions::ConfigurationError>(),
    )?;
    Ok(())
}
