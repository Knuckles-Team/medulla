//! Layer: engine.
//! medulla-rdf — native RDF/SPARQL surface over the medulla property-graph
//! (Lane W increment 1: W1 `CONCEPT:MEDULLA-KG.ontology.kg-native-rdf-sparql`, W2 `CONCEPT:MEDULLA-KG.ontology.concept-11`).
//!
//! This is the productionized form of the `spike/rdf-owl` feasibility spike. It
//! proves — and now ships — that RDF/SPARQL sit NATIVELY over the engine's
//! property-graph + redb substrate (NOT as a Python layer):
//!
//!   * `mapping` (W1) — the RDF dataset ⇄ property-graph mapping plus Turtle /
//!     N-Triples parse + serialize round-trip. A resource object becomes a typed
//!     edge `{relationship: predicate}`; a literal object becomes a typed JSON property
//!     cell preserving its xsd datatype + `@lang`; `rdf:type` folds into the engine
//!     `type` label; a named graph is a graph in the registry.
//!   * multi-valued literals live in the same authoritative node image under a
//!     reserved typed property, so RDF has no secondary commit authority.
//!   * `sparql` (W2) — `spargebra`'s SPARQL 1.1 algebra COMPILED to scans over the
//!     engine's `GraphView` (BGP + FILTER + OPTIONAL + UNION + basic property
//!     paths). No second copy of the graph, no embedded oxigraph store.
//!
//! Pi contract: every dep is feature-gated OFF by default, so a `default`/`pi`
//! build links none of oxrdf/oxttl/spargebra (all pure-Rust regardless).

/// Re-export the oxrdf term model so callers (the engine handler) can name `Triple`
/// etc. without taking their own oxrdf dependency.
#[cfg(feature = "rdf")]
pub use oxrdf;

#[cfg(feature = "rdf")]
pub mod mapping;

#[cfg(feature = "rdf-xml")]
mod rdfxml;

/// MEDULLA-300 — the write-time constraint-guard hook the commit path invokes. Defined here
/// (below the SHACL/ICV engine in the DAG) so an upper layer — medulla-shacl's ICV policy —
/// can IMPLEMENT it without a dependency cycle. See [`update::execute`].
#[cfg(feature = "rdf")]
pub mod guard;

/// Re-export the spargebra SPARQL algebra/term/update model so the engine (the
/// `/sparql` HTTP endpoint) can name `Update` / `GraphUpdateOperation` without taking
/// its own spargebra dependency.
#[cfg(feature = "sparql")]
pub use spargebra;

#[cfg(feature = "sparql")]
pub mod sparql;

/// `ModalityContract` for SPARQL bindings (MEDULLA-FEDERATED-QUERY-R721.1).
#[cfg(feature = "contract")]
mod contract;
