//! Layer: handlers.
//! medulla-handler-jobs-workers: the moved partition of `medulla-handler-jobs`
//!
//! Hard cutover: no re-exports of the old paths (MEDULLA-CONTRACT-R076.3).
//!
//! Budget: 15,000 lines of Rust.

#![forbid(unsafe_code)]
#![deny(missing_docs)]

#[cfg(feature = "jobs")]
pub mod bundle_import_recovery;

#[allow(missing_docs)]
pub mod development_lane;

#[allow(missing_docs)]
pub mod mutation_outbox;

#[allow(missing_docs)]
pub mod native_write_authority;

pub mod quality_rule;

#[cfg(feature = "jobs")]
pub mod scheduler_config;

#[cfg(feature = "jobs")]
pub mod task_queue;

#[cfg(feature = "redb")]
pub mod worker_admission;

#[cfg(feature = "jobs")]
pub mod worker_registry;

#[cfg(feature = "jobs")]
#[allow(missing_docs)]
pub mod jobs;

// The ambient auth posture these tests run under (MEDULLA-CONTRACT-R056.18).
#[cfg(test)]
use medulla_test_ambient_auth as _;
