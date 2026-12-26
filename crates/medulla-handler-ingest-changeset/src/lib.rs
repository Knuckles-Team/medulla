//! Layer: handlers.
//! medulla-handler-ingest-changeset: the moved partition of `medulla-handler-ingest`
//!
//! Hard cutover: no re-exports of the old paths (MEDULLA-CONTRACT-R076.3).
//!
//! Budget: 15,000 lines of Rust.

#![forbid(unsafe_code)]
#![deny(missing_docs)]

/// Served data-prep declarations (MEDULLA-INGEST-WORKER-R001.1007).
pub mod data_prep_declaration;

/// Independent readback of one ingest write (MEDULLA-REPO-INGEST-R002.100).
pub mod ingest_readback;
/// Dataset lineage ingest (MEDULLA-UNIFIED-DATA-PLANE-R702.3).
pub mod lineage;
/// Served meeting transcript revisions and summaries
/// (MEDULLA-MEDIA-VOCAB-R001.101.3 / .4 / .5).
#[allow(missing_docs)] // fields mirror the medulla-types wire contracts
pub mod meeting_transcript;

/// Blob phase and path-set acceptance of source-changeset intake
/// (MEDULLA-SCM-R001, MEDULLA-SCM-R003.1).
#[cfg(feature = "blob")]
pub mod source_changeset;

/// `ReadTree` handler and the tree checkpoint written with an accepted
/// changeset (MEDULLA-SCM-R004).
#[cfg(feature = "blob")]
pub mod source_tree;
// MEDULLA-SCM-R009.1: the plan that inverts one changeset of a branch chain.
pub mod source_revert;

/// Projection, round-trip check and request build of a served `SubmitSymbolEdit`
/// (MEDULLA-SCM-R013.4).
#[cfg(feature = "blob")]
pub mod source_symbol_edit;

/// The history index written with an accepted changeset and the path-history
/// read (MEDULLA-SCM-R005).
#[cfg(feature = "blob")]
pub mod source_history;

/// Moved from the facade (MEDULLA-CONTRACT-R056).
#[cfg(all(feature = "query", feature = "modality-serving"))]
#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
pub mod web_ingest;
