//! Layer: contract.
//! medulla-agent-graph-types: Agent graphs, topology, delegation, policy
//! documents, concept lineages and agent fixtures (split from medulla-agent-types).
//!
//! Layer above medulla-agent-types (MEDULLA-CONTRACT-R056.11); it may depend
//! on medulla-agent-types and crates earlier in `[types_split].chain`. Budget: 15,000 lines of Rust.

#![forbid(unsafe_code)]
#![deny(missing_docs)]

#[cfg(any(test, feature = "test-support"))]
#[allow(missing_docs)] // docs pending: moved module (doc-fill lane removes this)
pub mod agent_fixtures;
#[allow(missing_docs)] // docs pending: moved module (doc-fill lane removes this)
pub mod agent_graph;
#[allow(missing_docs)] // docs pending: moved module (doc-fill lane removes this)
pub mod agent_topology;
#[allow(missing_docs)] // docs pending: moved module (doc-fill lane removes this)
pub mod concept_lineage;
#[allow(missing_docs)] // docs pending: moved module (doc-fill lane removes this)
pub mod delegation;
#[allow(missing_docs)] // docs pending: moved module (doc-fill lane removes this)
pub mod policy_document;
