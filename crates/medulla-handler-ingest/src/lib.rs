//! medulla-handler-ingest: method handlers (ingest). Split out of the `medulla-engine` facade (MEDULLA-CONTRACT-R056.11);
//! layer 5 of the crate layering (MEDULLA-CONTRACT-R056).

#![forbid(unsafe_code)]
#![deny(missing_docs)]

/// The graph read of a served `SpecStatus` (MEDULLA-SDLC-R005.3).
pub mod lifecycle_status;

#[cfg(test)]
mod lifecycle_tests;

/// Moved from the facade (MEDULLA-CONTRACT-R056).
#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
pub mod source_ingestion;

/// Research paper ingest: identity and receipt checks, mapping, citation edges
/// (MEDULLA-MEDIA-VOCAB-R002.5).
#[cfg(all(feature = "redb", feature = "blob"))]
pub(crate) mod paper_ingest;
