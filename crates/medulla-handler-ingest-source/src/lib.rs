//! Layer: handlers.
//! medulla-handler-ingest-source: modules split from medulla-handler-ingest-repository: source_ingestion.
//!
//! Budget: 15,000 lines of Rust.

#![forbid(unsafe_code)]
#![deny(missing_docs)]

#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
pub mod source_ingestion;
