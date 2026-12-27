//! medulla-server-api: server state, auth, access, mutation batch API and the crate-split seam traits. Split out of the `medulla-engine` facade (MEDULLA-CONTRACT-R056.11);
//! layer 2 of the crate layering (MEDULLA-CONTRACT-R056).

#![forbid(unsafe_code)]
#![deny(missing_docs)]

/// Moved from the facade (MEDULLA-CONTRACT-R056).
#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
pub mod anonymous;

/// Moved from the facade (MEDULLA-CONTRACT-R056).
#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
pub mod api;

/// Moved from the facade (MEDULLA-CONTRACT-R056).
#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
pub mod batch_compile;

/// Moved from the facade (MEDULLA-CONTRACT-R056).
#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
pub mod catalog_usage;
#[allow(missing_docs)]
pub mod source_query_authority;

/// Moved from the facade (MEDULLA-CONTRACT-R056).
#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
pub mod compute;

/// Moved from the facade (MEDULLA-CONTRACT-R056).
#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
pub mod denial_sample;

/// Moved from the facade (MEDULLA-CONTRACT-R056).
#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
pub mod handlers;

/// Moved from the facade (MEDULLA-CONTRACT-R056).
#[cfg(feature = "shacl")]
#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
pub mod icv_guard;

/// Foreground activity and the latest downtime selections (MEDULLA-DURABLE-KERNEL-R101.3).
pub mod downtime;

/// The bound one inline RDF body may hold and the one refusal message of an oversized body
/// (MEDULLA-FEDERATED-QUERY-R747.4).
pub mod rdf_body_bound;

/// Moved from the facade (MEDULLA-CONTRACT-R056).
#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
pub mod mutation_apply;

/// The policy of the repository enrichment (MEDULLA-INCREMENTAL-VIEWS-R018.8).
pub mod repository_enrichment;

/// The read and claim audit sink (MEDULLA-IDENTITY-R610.5).
pub mod read_audit;

/// Work that runs once inside the System bootstrap request (MEDULLA-REPO-INGEST-R006.6).
pub mod system_bootstrap;

/// The short wait of a call for its graphs (MEDULLA-DURABLE-KERNEL-R086.12).
pub mod opening_wait;

/// The joined views of the graphs a question reads together (MEDULLA-FEDERATED-QUERY-R768.1).
#[cfg(feature = "sparql")]
pub mod joined_views;

/// Moved from the facade (MEDULLA-CONTRACT-R056).
#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
pub mod request_scope;

/// Moved from the facade (MEDULLA-CONTRACT-R056).
#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
pub mod state;

/// Moved from the facade (MEDULLA-CONTRACT-R056).
#[cfg(any(test, feature = "test-support"))]
#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
pub mod test_support;

/// The writes the engine has admitted and not finished (MEDULLA-DURABLE-KERNEL-R034.2).
pub mod sealed_write;

/// Moved from the facade (MEDULLA-CONTRACT-R056).
#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
pub mod txn;

/// Moved from the facade (MEDULLA-CONTRACT-R056).
#[cfg(feature = "wasm-udf")]
#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
pub mod udf_catalog;

/// Moved from the facade (MEDULLA-CONTRACT-R056).
#[cfg(feature = "viz-static-export")]
#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
pub mod viz_engine;

/// Moved from the facade (MEDULLA-CONTRACT-R056).
#[cfg(feature = "viz-static-export")]
#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
pub mod viz_provenance;

#[cfg(feature = "shacl")]
#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
pub mod schema_compose;

/// Repository-index and blob reader seams for walkthrough validation (MEDULLA-ORCH-VOCAB-R013.7.4).
pub mod walkthrough_readers;
