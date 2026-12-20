//! medulla-table-constraints: the write-path constraint rules of the user-table
//! store, split from medulla-table-store — `NOT NULL` and `CHECK` evaluation,
//! foreign-key validation, `PRIMARY KEY`/`UNIQUE` enforcement, and the cell
//! coercion `ALTER COLUMN … TYPE` applies.
//!
//! Layer L4 (MEDULLA-CONTRACT-R056.11); it may depend only
//! on crates of a lower level. Budget: 15,000 lines of Rust.

#![forbid(unsafe_code)]
#![deny(missing_docs)]

#[cfg(feature = "sql")]
pub mod checks;
#[cfg(feature = "sql")]
pub mod coerce;
#[cfg(feature = "sql")]
pub mod foreign_key;
#[cfg(feature = "sql")]
pub mod unique;
