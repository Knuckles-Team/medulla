//! Layer: engine.
//! medulla-federation-foreign-sources: the moved partition of `medulla-federation`
//!
//! Hard cutover: no re-exports of the old paths (MEDULLA-CONTRACT-R076.3).
//!
//! Budget: 15,000 lines of Rust.

#![forbid(unsafe_code)]
#![deny(missing_docs)]

#[cfg(feature = "federation")]
pub mod clickhouse_foreign;

#[cfg(feature = "federation")]
#[allow(missing_docs)]
pub mod federation;

#[cfg(feature = "federation")]
#[allow(missing_docs)]
pub mod federation_ssrf;

#[cfg(feature = "federation-sql")]
#[allow(missing_docs)]
pub mod federation_trino;

#[cfg(feature = "federation-sql")]
pub mod sql_target;

#[cfg(feature = "federation")]
pub mod inline_source;

#[cfg(feature = "federation")]
pub mod sqlite_foreign;

#[cfg(feature = "federation")]
pub mod warehouse_foreign;

#[cfg(feature = "federation")]
#[allow(missing_docs)]
pub mod federation_opt;

// The ambient auth posture these tests run under (MEDULLA-CONTRACT-R056.18).
#[cfg(test)]
use medulla_test_ambient_auth as _;
