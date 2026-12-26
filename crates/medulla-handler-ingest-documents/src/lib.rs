//! Layer: handlers.
//! medulla-handler-ingest-documents: the moved partition of `medulla-handler-ingest`
//!
//! Hard cutover: no re-exports of the old paths (MEDULLA-CONTRACT-R076.3).
//!
//! Budget: 15,000 lines of Rust.

#![forbid(unsafe_code)]
#![deny(missing_docs)]

#[cfg(test)]
use medulla_test_own_writes as _;

#[cfg(all(feature = "query", feature = "modality-serving"))]
pub mod document_delete;

pub mod source_ingestion;
