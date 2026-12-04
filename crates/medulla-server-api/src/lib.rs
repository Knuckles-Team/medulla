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
pub mod authority_context;

#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
pub mod batch_compile;

/// Moved from the facade (MEDULLA-CONTRACT-R056).
#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
pub mod carrier;
pub mod catalog_usage;
#[allow(missing_docs)]
pub mod source_query_authority;

/// `ClientSession` record admission (MEDULLA-IDENTITY-R705).
pub mod client_session;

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
#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
pub mod http1;

/// Moved from the facade (MEDULLA-CONTRACT-R056).
#[cfg(feature = "shacl")]
#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
pub mod icv_guard;

/// Moved from the facade (MEDULLA-CONTRACT-R056).
#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
pub mod identity_view;

/// Foreground activity and the latest downtime selections (MEDULLA-DURABLE-KERNEL-R101.3).
pub mod downtime;

/// Typed server-config knob loader (MEDULLA-CONTRACT-R058).
pub mod knob_config;
/// The bound one inline RDF body may hold and the one refusal message of an oversized body
/// (MEDULLA-FEDERATED-QUERY-R747.4).
pub mod rdf_body_bound;

/// Moved from the facade (MEDULLA-CONTRACT-R056).
#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
pub mod mutation_apply;

/// Admission steps that run before a write set is compiled (MEDULLA-IDENTITY-R023.9).
pub mod mutation_batch;

/// Moved from the facade (MEDULLA-CONTRACT-R056).
#[cfg(feature = "oidc")]
#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
pub mod oidc;

/// Moved from the facade (MEDULLA-CONTRACT-R056).
#[cfg(feature = "redb")]
#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
pub mod outbox_operator;

/// The read and claim audit sink (MEDULLA-IDENTITY-R610.5).
pub mod read_audit;

/// Read scope: visible knowledge units and tenant placement (MEDULLA-IDENTITY-R023.3).
pub mod read_scope;

/// Moved from the facade (MEDULLA-CONTRACT-R056).
#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
pub mod request_replay;

/// Moved from the facade (MEDULLA-CONTRACT-R056).
#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
pub mod request_scope;

/// Moved from the facade (MEDULLA-CONTRACT-R056).
#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
pub mod routed_write_coalescer;

/// Moved from the facade (MEDULLA-CONTRACT-R056).
#[cfg(feature = "security")]
#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
pub mod service_grant;

/// The server's explicit process state (MEDULLA-SDLC-R023).
pub mod server_context;

/// Moved from the facade (MEDULLA-CONTRACT-R056).
#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
pub mod state;

/// Moved from the facade (MEDULLA-CONTRACT-R056).
#[cfg(any(test, feature = "test-support"))]
#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
pub mod test_support;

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
