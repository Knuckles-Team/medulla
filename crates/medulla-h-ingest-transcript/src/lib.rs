//! medulla-h-ingest-transcript: the moved partition of `medulla-h-ingest`
//!
//! Hard cutover: no re-exports of the old paths (MEDULLA-CONTRACT-R076.3).
//!
//! Budget: 15,000 lines of Rust.

#![forbid(unsafe_code)]
#![deny(missing_docs)]

#[cfg(all(feature = "query", feature = "modality-serving"))]
pub mod document_delete;

pub mod source_ingestion;
