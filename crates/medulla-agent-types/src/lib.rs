//! medulla-agent-types: Agent components, libraries, templates, ontologies and
//! guardrails (split from the original agent types).
//!
//! Layer L1 (MEDULLA-CONTRACT-R056.11); it may depend only
//! on crates earlier in `[types_split].chain`. Budget: 25,000 lines of Rust. Specs that land here: orchestration-vocabulary (types).

#![forbid(unsafe_code)]
#![deny(missing_docs)]

// RF-020 — durable Agent Library identity and mutation-context contracts. The
// physical table and transaction adapter live above this pure-data crate.
#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
pub mod agent_component;
#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
pub mod agent_library;
#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
pub mod agent_template;
// Ontology and policy guardrail vocabulary (MEDULLA-ORCH-VOCAB-R007/R811).
#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
pub mod agent_ontology;
#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
pub mod agent_guardrail;
