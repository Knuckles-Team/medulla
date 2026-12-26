//! Layer: engine.
//! medulla-rdf-update: SPARQL Update, JSON-LD and the RDF form of a connector pack.
//! Budget: 15,000 lines of Rust.

/// The module `archimate_types`.
#[cfg(feature = "rdf")]
pub mod archimate_types;
/// The module `graph_media`.
#[cfg(feature = "rdf")]
pub mod graph_media;
/// / MEDULLA-136 — hand-rolled JSON-LD 1.1 serialization + parse over the medulla-rdf term model,
/// / built directly on `serde_json` (NO heavy JSON-LD crate). Expanded + compacted
/// / (`@context`) writers and an expanded/compacted parser (`@id`/`@type`/`@value`/
/// / `@graph`). Behind `rdf` — so it links under plain `rdf`/`sparql` (and is pi-safe),
/// / unlike the `oxjsonld`-backed [`mapping::to_jsonld`] (out-of-pi `json-ld` feature).
#[cfg(feature = "rdf")]
pub mod jsonld;
/// / Served canonical hash of a Turtle payload (MEDULLA-TYPED-PACKS-R809).
#[cfg(feature = "rdf")]
pub mod ontology_hash;
/// The module `open_metadata_types`.
#[cfg(feature = "rdf")]
pub mod open_metadata_types;
/// / Pure connector-pack RDF preprocessing shared with admission.
#[cfg(feature = "rdf")]
pub mod pack;
/// / SPARQL 1.1 UPDATE executed over the native property-graph write ops (CONCEPT:MEDULLA-KG.query.named-graph-support):
/// / INSERT/DELETE DATA, DELETE/INSERT … WHERE, CLEAR/CREATE/DROP GRAPH, with named-graph
/// / routing through the `GraphStore` trait. Behind `sparql` (needs spargebra's Update).
#[cfg(feature = "sparql")]
pub mod update;
/// Holds the modules of `sparql`.
#[cfg(feature = "sparql")]
pub mod sparql {
    /// The module `sparql::shape`.
    pub mod shape;
}
