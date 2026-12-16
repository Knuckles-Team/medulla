//! medulla-server-graph-served-methods: the served method handlers that write through the graph
//! gateway — glossary, stewardship, dashboard assets, credential receipts, policy evolution,
//! change-envelope drafts, SPARQL update and staged RDF writes — split from medulla-server-graph.
//!
//! Layer F10 (MEDULLA-CONTRACT-R056.11); it may depend only
//! on crates of a lower level. Budget: 15,000 lines of Rust. Specs that land here: none yet.

#![recursion_limit = "256"]
#![forbid(unsafe_code)]
#![deny(missing_docs)]

pub mod dispatch;

// The ambient auth posture these tests run under (MEDULLA-CONTRACT-R056.18).
#[cfg(test)]
use medulla_test_ambient_auth as _;
