//! Layer: service.
//! medulla-persistence-records: Persisted agent component, graph, library, revision and template records.
//!
//! Budget: 15,000 lines of Rust. Specs that land here: none yet.

#![forbid(unsafe_code)]
#![deny(missing_docs)]

// The three-layer native agent hierarchy (RF-ADR-008) is a set of durable redb
// owners; every consumer is itself `redb`-gated.
#[cfg(feature = "redb")]
#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
pub mod agent_component;
#[cfg(all(any(test, feature = "test-support"), feature = "redb"))]
#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
pub mod agent_fixtures;
#[cfg(feature = "redb")]
#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
pub mod agent_graph;
#[cfg(feature = "redb")]
#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
pub mod agent_library;
#[cfg(feature = "redb")]
#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
pub mod agent_pin_resolution;
#[cfg(feature = "redb")]
#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
pub mod agent_revision;
#[cfg(feature = "redb")]
#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
pub mod agent_template;
#[cfg(feature = "redb")]
pub mod catalog_snapshot;
#[cfg(feature = "redb")]
#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
pub mod decision_jobs;
#[cfg(feature = "redb")]
pub mod previous_decision_form;
// EH-345: the fleet catalog's one read over the AgentComponent owner.
#[cfg(feature = "redb")]
#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
pub mod fleet_components;

/// What stays here of `connector_pack_rows`.
#[cfg(feature = "redb")]
pub mod connector_pack_rows {
    pub mod admitted;
    pub mod content_pointer;
    pub(crate) mod joined;
    mod source_approval;
    #[cfg(any(test, feature = "test-support"))]
    mod test_access;
}
