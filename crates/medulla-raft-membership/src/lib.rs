//! Layer: service.
//! medulla-raft-membership: the moved partition of `medulla-raft`
//!
//! Hard cutover: no re-exports of the old paths (MEDULLA-CONTRACT-R076.3).
//!
//! Budget: 15,000 lines of Rust.

#![forbid(unsafe_code)]
#![deny(missing_docs)]

#[cfg(feature = "raft")]
#[allow(missing_docs)]
pub mod raft;

// The ambient auth posture these tests run under (MEDULLA-CONTRACT-R056.18).
#[cfg(test)]
use medulla_test_ambient_auth as _;
