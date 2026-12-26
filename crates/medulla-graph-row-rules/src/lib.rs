//! Layer: graph-core.
//! medulla-graph-row-rules: Which rows of a graph a reader may see, and the JSONPath those rules read a row with.
//! Budget: 15,000 lines of Rust.

#![forbid(unsafe_code)]
#![deny(missing_docs)]

/// / CONCEPT:MEDULLA-KG.compute.jsonpath-evaluator — pure-Rust JSONPath evaluator + Postgres-`@>` containment.
#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
pub mod jsonpath;
/// / The bounded per-actor, version-and-generation-keyed cache mechanism the two RLS read
/// / caches (`rls_projection_cache`, `rls_view_cache`) share; each of those modules keeps
/// / its own rationale and names this type. Gated with them.
#[cfg(feature = "security")]
#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
pub mod per_actor_cache;
/// The module `rls`.
#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
pub mod rls;
/// The module `unreadable`.
pub mod unreadable;
