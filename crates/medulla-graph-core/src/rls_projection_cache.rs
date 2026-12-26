// CONCEPT:MEDULLA-KG.sharding.row-level-security (D-OP-1 / D-OB-20) — bounded per-actor
// cache for `GraphReadAuthority::project_core`'s RLS projection.
//
// ## Why this exists
//
// `project_core` (the `medulla` crate's `src/server/access.rs`) materializes
// a SECOND `GraphCore` on every RLS-active read: sort + clone every visible node,
// sort + clone every visible edge, and copy every visible embedding out of the
// semantic store — `O(V log V + E log E + V*d)`. Unpatched, it pays this on EVERY
// call, independent of what was actually asked for (a `HasNode` point lookup paid
// the same cost as a full graph dump). Measured live against `__commons__`
// (25,075 nodes, 1024-dim embeddings): ~103 MB memcpy'd per call, 2.7-3.0s per
// `HasNode` against a 50ms budget (D-OB-20 — "the engine is ~17,000x slower than
// its own healthy baseline").
//
// The Cypher/RDF read paths (`src/server/handlers/query.rs`, `rdf.rs`) avoid the
// second-graph cost entirely: they call `GraphCore::analysis_snapshot()` +
// `IsolationLayer::filter_view` directly on the OWNED snapshot and execute against
// that filtered `GraphView` in place — no second `GraphCore` is ever built. That
// mechanism is NOT directly reusable for `project_core`'s callers as a drop-in,
// though: every primitive/algorithm handler downstream of `try_handle`'s terminal
// match (`has_node`, `get_neighbors`, `shortest_path`, community mining, semantic
// search, …) is written against `&GraphCore`/`Arc<GraphCore>`, not `&GraphView`.
// Rewriting every one of them to accept a `GraphView` (or thread an isolation-aware
// context through each primitive) is a materially larger, more invasive change than
// caching the existing, already-correct materialization — see
// `docs/architecture/d-op-1-projection-cache.md` option (c) for the full accounting
// of why that path was assessed and not chosen as the primary fix.
//
// ## What this does instead
//
// Cache the materialized `Arc<GraphCore>` PER ACTOR, invalidated the moment the
// source graph's `version()` (already bumped once per committed write) advances —
// the SAME invalidate-on-version-change idiom `GraphCore::ontology_index` /
// `label_index` already use for their own lazy caches (`crates/medulla-core/src/graph.rs`),
// extended to be per-actor because unlike those two (actor-agnostic), an RLS
// projection is PER-ACTOR: two concurrent, distinct actors must never evict or
// observe each other's entry.
//
// Correctness: a cache hit fires ONLY when (actor, version) match exactly. The
// projection is a pure function of (source graph content, actor's ACL grants) at a
// given version, so a hit returns byte-identical content to a fresh rebuild for that
// same (actor, version) pair — this is an amortization of `project_core`'s existing
// guarantee, not a relaxation of it. See
// `alice_and_bob_same_tenant_shared_graph_cannot_observe_each_others_rows`
// (`src/server/access.rs`) — the correctness oracle a cache must not disturb — plus
// the write-then-reread invalidation case added alongside this cache in the same
// file.
//
// Building a fresh projection is the expensive operation this cache exists to
// amortize, so it MUST NOT run while holding this cache's lock (that would simply
// move the O(V) stall from "every call" to "every call that loses a race with a
// rebuild", and would block unrelated actors' cache HITS behind one actor's
// cold-miss rebuild). Callers therefore: read-check under the lock, drop it, build
// off-lock on a miss, then re-acquire briefly to store. A concurrent miss for the
// same actor may redundantly rebuild — both rebuilds are pure functions of the same
// (actor, version) and produce identical content, so this is a wasted CPU cycle
// under a race, never a correctness hazard.

use crate::graph::GraphCore;
use medulla_graph_row_rules::per_actor_cache::PerActorCache;

/// The per-actor `project_core` cache. One instance lives on each [`GraphCore`], gated
/// behind the `security` feature (the only build where `project_core`'s expensive path is
/// ever reached — see `GraphReadAuthority::is_active`).
///
/// The bounded LRU, the `(actor, version)` hit rule and the whole-image `generation` race
/// check are [`PerActorCache`]'s; this alias only fixes what is cached.
pub type ProjectionCache = PerActorCache<GraphCore>;
