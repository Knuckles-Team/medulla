//! Layer: contract.
//! medulla-decision-memory-types: The evidence a decision remembers: claims, beliefs, memory events, failures and skill telemetry.
//! Budget: 15,000 lines of Rust.

/// MEDULLA-DECISION-ENGINE-R700.1 — belief revision wire types.
#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
pub mod belief_revision;
/// MEDULLA-DECISION-ENGINE-R652.1 — research claims, evidence and sealed artifacts.
#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
pub mod claims;
/// MEDULLA-DECISION-ENGINE-R152.1 — the `ContextFacts` wire types, shared with the protocol
/// crate (a wire type, not a decision type), and the evidence class they cite.
#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
pub mod context_facts;
/// MEDULLA-DECISION-ENGINE-R701.1 — failure records, patterns and gap topics.
#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
pub mod failure_patterns;
/// / Memory events and the topic table (MEDULLA-DECISION-ENGINE-R073.6).
pub mod memory_events;
/// The module `skill_telemetry`.
#[allow(missing_docs)] // docs pending: reached across the crate split
pub mod skill_telemetry;
/// MEDULLA-DECISION-ENGINE-R153.1 — source table of contents and line index.
#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
pub mod source_toc;
