//! medulla-graph-core: In-memory property graph, its indexes, paths, projections and JSONPath.
//!
//! Layer L3 (MEDULLA-CONTRACT-R056.11); it may depend only
//! on crates of a lower level. Budget: 15,000 lines of Rust. Specs that land here: durable-graph-kernel (graph).

#![forbid(unsafe_code)]
#![deny(missing_docs)]

#[cfg(feature = "contract")]
mod contract;

#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
pub mod broker_keys;
/// The node-property keys a reasoning pass writes its entailments under, and served SPARQL
/// reads them back from (MEDULLA-FEDERATED-QUERY-R748).
pub mod inference_keys {
    /// Classes a reasoning pass entailed for the node (one string per class, from
    /// `rdfs:domain` and `rdfs:range`); read as `rdf:type` triples.
    pub const INFERRED_TYPES_KEY: &str = "inferred_types";

    /// Links a reasoning pass entailed over a pair the graph already connects: one
    /// `{predicate, object, inference_type}` per link, kept on the subject so the asserted
    /// edge stays untouched.
    pub const INFERRED_LINKS_KEY: &str = "inferred_links";
}
#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
pub mod graph;
#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
pub mod index;
/// CONCEPT:MEDULLA-KG.compute.jsonpath-evaluator — pure-Rust JSONPath evaluator + Postgres-`@>` containment.
#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
pub mod jsonpath;
pub mod memory_snapshot;
/// The bounded per-actor, version-and-generation-keyed cache mechanism the two RLS read
/// caches (`rls_projection_cache`, `rls_view_cache`) share; each of those modules keeps
/// its own rationale and names this type. Gated with them.
#[cfg(feature = "security")]
#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
pub(crate) mod per_actor_cache;
#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
pub mod rls;
/// CONCEPT:MEDULLA-KG.sharding.row-level-security (D-OP-1 / D-OB-20) — bounded per-actor
/// cache for `GraphReadAuthority::project_core`'s RLS projection, so a repeat read
/// by the same actor at an unchanged graph version reuses the materialized
/// projection instead of rebuilding it (sort+clone every visible node/edge, copy
/// every visible embedding) on every single call. Gated with `security` — it is
/// only ever consulted from the `security`-gated half of `project_core`.
#[cfg(feature = "security")]
#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
pub(crate) mod rls_projection_cache;
/// CONCEPT:MEDULLA-KG.sharding.row-level-security (perf/cold-query-floor-analysis) — bounded
/// per-actor cache of the RLS-FILTERED `GraphView` `Method::CypherQuery`'s cache-miss
/// path builds, structurally a sibling of `rls_projection_cache` (same per-actor +
/// whole-image-`generation` idiom) but caching the lighter-weight `GraphView` instead of
/// a second whole `GraphCore`. See `crate::rls_view_cache` for the full rationale —
/// UNCOMPILED proposed fix, not yet wired into any caller.
#[cfg(feature = "security")]
#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
pub(crate) mod rls_view_cache;
pub mod row_markings;
/// CONCEPT:MEDULLA-KG.compute.scene-graph-primitives — scene-graph / 3D world-model primitives (poses, transform
/// composition, AABBs). Pure deterministic math; the `GraphCore` scene methods
/// (`add_scene_object`, `world_transform`, spatial relations) live in `graph`.
#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
pub mod scene;
pub mod unreadable;

/// The caches of narrowed copies, for the white-box tests in `medulla-graph-core-tests`.
#[cfg(all(feature = "security", any(test, feature = "test-support")))]
pub mod test_access {
    pub use crate::per_actor_cache::CAPACITY;
    pub use crate::rls_projection_cache::ProjectionCache;
    pub use crate::rls_view_cache::FilteredViewCache;
}
