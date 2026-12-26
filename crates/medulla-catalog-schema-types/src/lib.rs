//! Layer: contract.
//! medulla-catalog-schema-types: The declared schema of a graph, its approval, drift and repair, and the domain packs.
//! Budget: 15,000 lines of Rust.

#![forbid(unsafe_code)]
#![deny(missing_docs)]

/// MEDULLA-TYPED-PACKS-R097.1 — one typed, versioned domain vocabulary (classes,
/// enumerations, properties, alignment to an upper ontology), published through
/// the pack import boundary above `connector_pack`. Pure data; validation lives
/// here, import wiring lands in a later child requirement.
#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
pub mod domain_pack;
/// X9 — keyed schema sources (shapes + ontology) on one request graph, and the
/// composed digest that identifies the set in force.
#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
pub mod graph_schema;
