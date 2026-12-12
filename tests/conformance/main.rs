//! Conformance harness for the pinned `galen-core-v1` oracle.
//!
//! The harness is one integration-test binary, organized as ports and
//! adapters. The domain modules are pure and have no file, process, or clock
//! access. Two driven ports face outward: an oracle port, implemented by a
//! recorded-corpus adapter and a Java subprocess adapter, and a candidate port,
//! implemented by prediction-backed test candidates. Tests are the composition
//! root. Nothing here is compiled into the library crate.

mod acceptance;
#[cfg(test)]
mod acceptance_tests;
mod answer;
mod bdd;
mod candidate;
#[cfg(test)]
mod candidate_tests;
mod classify;
#[cfg(test)]
mod classify_properties;
#[cfg(test)]
mod classify_tests;
mod compare;
#[cfg(test)]
mod compare_tests;
mod corpus;
mod corpus_check;
#[cfg(test)]
mod corpus_tests;
mod domain;
#[cfg(test)]
mod fixture_server;
mod java;
#[cfg(all(test, unix))]
mod java_tests;
mod live;
mod manifest;
mod model;
#[cfg(test)]
mod model_tests;
mod pin;
#[cfg(test)]
mod production;
#[cfg(test)]
mod production_tests;
mod query;
mod record;
mod recorded;
mod report;
#[cfg(test)]
mod report_tests;
mod run_dir;
mod seal;
mod structure;
mod test_support;
#[cfg(test)]
mod width_bdd;
#[cfg(test)]
mod width_browser;
#[cfg(test)]
mod width_reference;
mod wire;
#[cfg(test)]
mod witness_tests;
