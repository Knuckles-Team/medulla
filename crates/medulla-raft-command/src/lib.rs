//! Layer: service.
//! medulla-raft-command: the replicated Raft command schema split out of
//! `medulla-raft` — the typed, AEAD-sealed [`command::ReplicatedMutation`], its
//! native command catalog, the sanitized modality command, and the
//! [`request::RaftRequest`] envelope that carries them through the log.
//!
//! Hard cutover: no re-exports of the old paths (MEDULLA-CONTRACT-R077.3).
//!
//! Budget: 15,000 lines of Rust.

#![forbid(unsafe_code)]
#![deny(missing_docs)]

#[cfg(feature = "raft")]
pub mod command;

#[cfg(all(feature = "raft", feature = "modality-serving"))]
pub mod modality;

#[cfg(feature = "raft")]
pub mod request;

// The ambient auth posture these tests run under (MEDULLA-CONTRACT-R056.18).
#[cfg(test)]
use medulla_test_ambient_auth as _;
