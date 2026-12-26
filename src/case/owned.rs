//! Owned case inputs for supervised, cross-thread execution.
//!
//! A supervised run outlives the caller's borrow of [`CaseRequest`], so the
//! native and Python boundaries clone the compiled contract and scenario into
//! this module's [`OwnedCaseRequest`] before dispatch.

use super::{CaseRequest, Scenario, Viewport};
use crate::contract::Contract;

/// One case's inputs with owned values, safe to move to a worker thread.
///
/// A supervised run must outlive the caller's borrow of a [`CaseRequest`], so
/// the Python and native boundaries clone the compiled contract and scenario
/// into this value before dispatch.
///
/// # Examples
///
/// ```rust
/// use gallus::{
///     case::{CaseRequest, Dpr, OwnedCaseRequest, Scenario, Selector, Url, Viewport},
///     contract::Contract,
/// };
///
/// let contract = Contract::from_galen(
///     "@objects\n    checkout css #checkout\n\n= Checkout =\n    checkout:\n        width 1 px\n",
///     "galen-core-v1",
/// )?;
/// let scenario = Scenario::new(
///     Url::new("http://127.0.0.1:8000/control.html").expect("the URL is admitted"),
///     Selector::new("[data-test-ready]").expect("the selector is admitted"),
///     "control",
///     "width-v1",
/// )
/// .expect("the scenario is admitted");
/// let viewport = Viewport::new(1280, 800, Dpr::new(1.0).expect("1.0 is admitted"))
///     .expect("the viewport is admitted");
/// let owned = OwnedCaseRequest::new(contract, scenario, viewport);
/// let borrowed: CaseRequest<'_> = owned.borrowed();
/// assert_eq!(
///     borrowed.viewport.width(),
///     1280,
///     "the owned viewport is retained"
/// );
/// # Ok::<(), gallus::contract::ContractError>(())
/// ```
#[derive(Debug, Clone)]
pub struct OwnedCaseRequest {
    contract: Contract,
    scenario: Scenario,
    viewport: Viewport,
}

impl OwnedCaseRequest {
    /// Bundles owned inputs for one case.
    ///
    /// # Parameters
    ///
    /// - `contract`: the compiled width contract.
    /// - `scenario`: the scenario to measure.
    /// - `viewport`: the requested layout viewport.
    ///
    /// # Returns
    ///
    /// An owned request that can be moved onto a supervisor thread.
    #[must_use]
    pub const fn new(contract: Contract, scenario: Scenario, viewport: Viewport) -> Self {
        Self {
            contract,
            scenario,
            viewport,
        }
    }

    /// Borrows the request in the shape the case algebra consumes.
    ///
    /// # Returns
    ///
    /// A [`CaseRequest`] borrowing this value's contract and scenario.
    #[must_use]
    pub const fn borrowed(&self) -> CaseRequest<'_> {
        CaseRequest {
            contract: &self.contract,
            scenario: &self.scenario,
            viewport: self.viewport,
        }
    }
}
