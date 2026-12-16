//! medulla-server-semantic-stage-tests: the served proofs of the engine's semantic stage worker
//! (MEDULLA-FEDERATED-QUERY-R756), split from medulla-server-served-tests.
//!
//! Layer F11a (MEDULLA-CONTRACT-R056.11). Every module is a test module: the crate
//! is empty outside the test build.
//!
//! Budget: 15,000 lines of Rust.

#![recursion_limit = "256"]
#![forbid(unsafe_code)]
#![deny(missing_docs)]

#[cfg(all(
    test,
    unix,
    feature = "query",
    feature = "redb",
    feature = "ann-redb",
    feature = "blob",
    feature = "shacl",
    feature = "security"
))]
mod semantic_stage_worker_tests;

// The ambient auth posture these tests run under (MEDULLA-CONTRACT-R056.18).
#[cfg(test)]
use medulla_test_ambient_auth as _;
