//! medulla-handler-admin-tests: the served tests of the admin handlers (connector packs, component content,
//! package validation, seed imports) over the `medulla-handler-admin` crate.
//!
//! Every module is a test module: the crate is empty outside the test build. It is a dev-dependency only and
//! turns on the admin `test-support` feature for its own test build (MEDULLA-CONTRACT-R077.3).

#![forbid(unsafe_code)]
#![deny(missing_docs)]
#![cfg(test)]

#[cfg(all(feature = "redb", feature = "blob"))]
mod component_content_tests;
#[cfg(all(feature = "redb", feature = "blob"))]
mod connector_pack_served;
#[cfg(feature = "redb")]
mod package_validation_tests;
#[cfg(all(feature = "rdf", feature = "shacl"))]
mod seed_tests;

// The ambient auth posture these tests run under (MEDULLA-CONTRACT-R056.18).
use medulla_test_ambient_auth as _;
