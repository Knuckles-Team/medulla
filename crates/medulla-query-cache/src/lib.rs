//! medulla-query-cache: Dependency scopes, the version-keyed query-result cache and the projection catalog.
//!
//! Layer L3 (MEDULLA-CONTRACT-R056.11); it may depend only
//! on crates of a lower level. Budget: 15,000 lines of Rust. Specs that land here: none yet.

#![forbid(unsafe_code)]
#![deny(missing_docs)]

/// Whether something kept until the millisecond `until_ms` may no longer be served; without one,
/// time alone never ends it (MEDULLA-IDENTITY-R943).
pub fn time_is_up(until_ms: Option<u64>) -> bool {
    until_ms.is_some_and(|until| {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(true, |now| now.as_millis() >= u128::from(until))
    })
}

/// CONCEPT:MEDULLA-KG.coordination.dependency-scoped-cache-invalidation (W1.6/P7) — the per-graph
/// dependency clock backing the result cache's dependency-scoped invalidation: a write
/// bumps only the label / property-key / node / edge dimensions it actually touched, so a
/// cached query result survives every write whose change-set is DISJOINT from the query's
/// dependency set. Gated with the result cache it serves.
#[cfg(feature = "result-cache")]
#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
pub mod dep_scope;
/// CONCEPT:MEDULLA-KG.query.named-graph-projection-catalog (W4.5 / N5) — the `gds.graph.project`-
/// equivalent named/materialized graph-projection catalog, invalidated via the SAME `dep_scope`
/// `DepClock` the result cache's dependency-scoped entries use. Gated with it (needs the clock).
#[cfg(feature = "result-cache")]
#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
pub mod projection_catalog;
#[cfg(feature = "result-cache")]
#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
pub mod result_cache;
