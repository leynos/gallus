//! `Gallus` — a Rust toolkit for testing responsive web layouts.
//!
//! The library compiles the admitted `galen-core-v1` contract surface
//! ([`contract`]) and classifies width measurements ([`width`]). Browser
//! execution and the Python facade are added by later milestones of roadmap
//! task 1.1.2; neither is implied by the presence of this crate.

pub mod agent_browser;
pub mod case;
pub mod contract;
pub mod width;
