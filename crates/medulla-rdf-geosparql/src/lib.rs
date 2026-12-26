//! Layer: engine.
//! medulla-rdf-geosparql — the OGC GeoSPARQL baseline (CONCEPT:MEDULLA-KG.ontology.concept-10):
//! the `geo:`/`geof:` vocabulary, `geo:wktLiteral` parsing, the core `geof:` spatial FILTER
//! functions lowered onto the pure-Rust `medulla-geo` crate, and the per-graph R-tree over the
//! bounding boxes of a graph's WKT literals (MEDULLA-FEDERATED-QUERY-R709.7).
//!
//! Layer below medulla-rdf, which it split from: medulla-rdf's SPARQL evaluator calls these
//! functions under its `geosparql` feature. Budget: 15,000 lines of Rust.

/// OGC GeoSPARQL vocabulary, literal parsing and the `geof:` spatial functions.
pub mod geosparql;

/// Per-graph R-tree over the bounding boxes of a graph's `geo:wktLiteral` objects, maintained
/// on write and consulted by the spatial functions (MEDULLA-FEDERATED-QUERY-R709.7).
pub mod spatial_index;
