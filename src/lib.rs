//! `Gallus` — a Rust toolkit for testing responsive web layouts.
//!
//! The library compiles the admitted `galen-core-v1` contract surface
//! ([`contract`]), classifies width measurements ([`width`]), evaluates cases
//! through the browser-independent algebra in [`case`], and drives the
//! agent-browser process adapter in [`agent_browser`]. The `python/` directory
//! holds a separate `PyO3` extension crate that wraps this library; the core
//! crate does not link Python or install a runtime subscriber.

pub mod agent_browser;
pub mod case;
pub mod contract;
pub mod width;
