//! medulla-h-ingest-transcript: the moved partition of `medulla-h-ingest`
//!
//! Hard cutover: no re-exports of the old paths (MEDULLA-CONTRACT-R076.3).
//!
//! Budget: 15,000 lines of Rust.

#![forbid(unsafe_code)]
#![deny(missing_docs)]

#[cfg(all(feature = "query", feature = "modality-serving"))]
#[allow(missing_docs)]
pub mod document_delete;

#[allow(missing_docs)] 
pub mod source_ingestion;

// The ambient auth posture these tests run under (MEDULLA-CONTRACT-R056.18).
#[cfg(test)]
use medulla_test_ambient_auth as _;
