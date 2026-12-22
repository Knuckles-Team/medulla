//! medulla-store-apply-development-lane-tests: the development-lane and
//! restore round-trip test partitions of the store-apply test composition, split
//! from medulla-store-apply-tests.
//!
//! Layer F2c (MEDULLA-CONTRACT-R056.11). Every module is a test module: the crate is
//! empty outside the test build. It is a dev-dependency only.
//!
//! Budget: 15,000 lines of Rust.

#![recursion_limit = "256"]
#![forbid(unsafe_code)]
#![deny(missing_docs)]
#![cfg(test)]

#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
mod development_lane_tests;
#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
mod restore_round_trip_tests;

mod graph_delete_tests;
