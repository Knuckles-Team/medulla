//! medulla-protocol-types-tests: the white-box tests of the method registry, the mutation
//! batch and the change envelope, split from `medulla-protocol-types`.
//!
//! Layer F5b (MEDULLA-CONTRACT-R056.11). Every module is a test module: the crate is empty
//! outside the test build. It is a dev-dependency only and turns on the origin's
//! `test-support` feature for its own test build.

#![forbid(unsafe_code)]
#![deny(missing_docs)]
#![cfg(test)]

mod canonical_frame_tests;
mod canonical_msgpack_tests;
mod carrier_tests;
mod change_envelope_tests;
mod commit_tests;
mod governed_wire_codes;
mod identity_tests;
mod mutation_batch_machine_tests;
mod mutation_batch_tests;
mod node_transaction_time_tests;
mod protocol_tests;
mod source_batch_tests;
#[cfg(feature = "sparql")]
mod sparql_dataset_tests;
