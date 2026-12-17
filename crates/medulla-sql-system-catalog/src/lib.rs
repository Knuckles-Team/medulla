//! medulla-sql-system-catalog: the synthetic read-only `pg_catalog` and `information_schema`
//! views and the catalog scalar functions a SQL read registers into its session context.
//!
//! Layer L4c (MEDULLA-CONTRACT-R056.11); it may depend only on crates of a lower level, so it
//! never names `medulla-sql`: the executor hands it a typed `SystemCatalogInputs`. Budget:
//! 15,000 lines of Rust.

#![forbid(unsafe_code)]
#![deny(missing_docs)]

#[cfg(feature = "sql")]
mod catalog;
#[cfg(feature = "sql")]
mod catalog_constraints;
#[cfg(feature = "sql")]
mod catalog_matviews;

#[cfg(feature = "sql")]
pub use catalog::{
    reads_session_views, refuse_catalog_view_write, register_system_catalogs, ActivityEvent,
    ActivityState, PgStatActivityRow, SystemCatalogInputs, ACTIVITY_MACHINE,
};
