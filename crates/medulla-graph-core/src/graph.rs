// CONCEPT:MEDULLA-KG.compute.graph-compute-engine - Core Graph Storage Module
//
// Core petgraph DiGraph CRUD operations, node/edge storage,
// serialization, ledger, and repository parsing.

use aho_corasick::{AhoCorasick, MatchKind};
use dashmap::DashMap;
use medulla_graph_schema_sources::GraphSchemaSources;
use parking_lot::{Mutex, RwLock, RwLockWriteGuard};
use petgraph::stable_graph::{NodeIndex, StableDiGraph};
use petgraph::visit::EdgeRef;
use std::collections::HashMap;
use std::sync::Arc;

mod analysis_support;
mod core_broker_claim;
mod core_broker_delivery;
mod core_broker_reclaim;
mod core_cache;
mod core_decay;
mod core_dirty;
mod core_edge_lifecycle;
mod core_edge_queries;
mod core_expand;
mod core_fork;
mod core_helpers;
mod core_index_changes;
mod core_index_nodes;
mod core_index_property;
mod core_index_visibility;
mod core_ledger;
mod core_memory;
mod core_neighborhood;
mod core_neighbors;
mod core_node_mutation;
mod core_node_queries;
mod core_ontology;
mod core_path_dirty;
mod core_path_queries;
mod core_property_queries;
mod core_readthrough;
mod core_scene;
mod core_schema_analysis;
mod core_state;
mod index_policy;
pub use index_policy::IndexPolicy;
mod core_stream_enqueue;
#[cfg(any(test, feature = "test-support"))]
pub mod core_test_access;
mod core_trajectory;
mod node_history;
mod rows;
mod rows_image;
mod snapshot;
mod txn_edges;
mod txn_maintenance;
mod txn_memory;
pub mod txn_nodes;
mod txn_scene;
mod txn_trajectory;
mod version_commits;
mod view;
mod write_watch;

use analysis_support::apply_decay;
pub use analysis_support::{
    match_props, vf2_match_views, DEFAULT_VF2_MAX_RESULTS, DEFAULT_VF2_MAX_STEPS,
};
pub use core_expand::{edge_weight, edge_weight_in_view, expand_hops, ExpandedHit, HopScope};
pub use core_helpers::{blob_relation_type, edge_endpoint_not_found};
use core_helpers::{push_ledger_impl, HexLedger};
pub use node_history::{
    install_node_history_limit, NodeHistory, NodeHistoryError, DEFAULT_NODE_HISTORY_REVISIONS,
};
pub use rows::GraphRows;
pub use rows_image::{ChangedRows, RowsImageRefusal};
pub use snapshot::{GraphSnapshot, GRAPH_SNAPSHOT_SCHEMA_VERSION};
pub use version_commits::VersionCommitLog;
#[cfg(feature = "test-support")]
pub use view::rows_beside;
pub use view::GraphView;
#[cfg(feature = "result-cache")]
pub use view::ProjectionScope;
pub use write_watch::{WriteWatch, WrittenRows};

/// The graph TOPOLOGY — the petgraph structure + the id→index map. Mutated only
/// under `GraphCore::topo` write lock, read under its read lock. Kept separate
/// from properties so that property reads/writes (the common hot path) never
/// contend on the structural lock. (Phase C-B)
#[derive(Debug, Default, Clone)]
pub struct Topology {
    pub graph: StableDiGraph<String, String>,
    pub node_map: HashMap<String, NodeIndex>,
}

/// Concurrent graph storage (Phase C-B — enterprise multi-write concurrency).
///
/// The store is split across independent locks so same-graph operations no longer
/// serialize behind one big lock:
/// * `topo` (RwLock) — structural changes (add/remove node/edge) take the write
///   lock; graph-traversal reads take the read lock. Structural edits never dangle
///   edges because the topology mutates atomically under one guard.
/// * `node_properties` / `edge_properties` (DashMap) — property reads and writes
///   are lock-free per key and DO NOT touch `topo`, so they run concurrently with
///   each other AND with topology writers/readers.
/// * `ledger` (Mutex), `semantic_store` (RwLock) — their own locks.
///
/// Mutations go through an explicit [`GraphTxn`] (holds `topo.write()` for its
/// duration), so multi-step atomic operations (a whole `batch_update`, the 3-pass
/// reasoning) hold ONE guard — the atomicity is visible in the code, not implied by
/// an outer lock. Single-op convenience methods open a one-shot txn. Properties are
/// `Arc<Vec<u8>>` (Phase C-A) so they move into/out of the DashMap and snapshots
/// without copying the bytes.
use medulla_result_types::compute_result::algorithms::OntologyMatch;

/// A built aho-corasick automaton over capability terms plus the per-pattern
/// metadata (parallel to the automaton's pattern ids). Cached on [`GraphCore`]
/// and reused while `node_count` matches the live store (CONCEPT:MEDULLA-ORCH.routing.lexical-capability-escalation).
#[derive(Debug)]
struct OntologyTermIndex {
    node_count: usize,
    ac: AhoCorasick,
    metas: Vec<OntologyMatch>,
}

/// Secondary property index (CONCEPT:MEDULLA-KG.query.concept-12): a bounded, demand-driven set of
/// per-key `value → node ids` maps for equality lookups. Built lazily on
/// [`GraphCore`] and invalidated by `mark_dirty()`, mirroring the label index.
///
/// Policy (bounded + opt-in so indexing every key can't blow up memory):
/// * `keys` are added on demand — a property key is indexed the FIRST time
///   `nodes_by_property` is called for it (and then reused), so we only pay for
///   the keys queries actually filter on.
/// * `MEDULLA_INDEXED_PROPERTIES` (comma-separated) pre-seeds keys to
///   index eagerly on the first build.
/// * `MEDULLA_MAX_INDEXED_PROPERTIES` (default 32) caps how many distinct
///   keys are ever indexed; once full, a new key is NOT added (the caller falls
///   back to a full scan). The cap is read once per build.
#[derive(Debug, Default)]
struct PropertyIndex {
    /// `key → (value → node ids)`. A value is the canonical string form of the
    /// property (see [`GraphCore::property_value_key`]).
    keys: HashMap<String, HashMap<String, Vec<String>>>,
}

/// Version stamps for the four lazy node-derived indexes (CONCEPT:MEDULLA-KG.storage.incremental-index-stamp,
/// W1.6/P7). See [`GraphCore::index_stamps`]. Each atomic holds the graph `version()` through
/// which the matching index's CONTENTS are current. A build stamps the version it scanned at; an
/// incremental `maintain_indexes` step stamps the batch's committed version. `mark_dirty` uses
/// the stamp to decide whether an index is stale (drop it) or already current (preserve it).
#[derive(Debug, Default)]
struct IndexStamps {
    label: std::sync::atomic::AtomicU64,
    node_id: std::sync::atomic::AtomicU64,
    property: std::sync::atomic::AtomicU64,
    path: std::sync::atomic::AtomicU64,
    /// perf/row-visibility-index sibling stamp for `GraphCore::visibility_index`,
    /// gated like the index itself — only meaningful under `security`.
    #[cfg(feature = "security")]
    visibility: std::sync::atomic::AtomicU64,
}

impl IndexStamps {
    /// Every index that is built holds the nodes of `version`.
    fn keep_all(&self, version: u64) {
        let stamps = [&self.label, &self.node_id, &self.property, &self.path];
        for stamp in stamps {
            stamp.store(version, std::sync::atomic::Ordering::Release);
        }
        #[cfg(feature = "security")]
        self.visibility
            .store(version, std::sync::atomic::Ordering::Release);
    }
}

/// Inverted JSONPath path-index (CONCEPT:MEDULLA-KG.compute.json-deep-indexing — document/JSON deep indexing): for
/// each indexed JSONPath, a `value → node ids` map (equality/`->>`) PLUS the set of
/// ids for which the path resolves to any value (existence/containment selectivity).
/// Built lazily on [`GraphCore`] and invalidated by `mark_dirty()`, mirroring the flat
/// [`PropertyIndex`] — so a `WHERE props->>'k' = 'v'` / `props @> '{"k":"v"}'` filter is
/// index-accelerated (candidate ids) instead of a full node scan.
///
/// Policy (bounded + demand-driven, exactly like [`PropertyIndex`], so a deep document
/// with many paths cannot blow up memory):
/// * a JSONPath is indexed the FIRST time it is queried (and then reused);
/// * `MEDULLA_INDEXED_JSON_PATHS` (comma-separated) pre-seeds paths;
/// * `MEDULLA_MAX_INDEXED_JSON_PATHS` (default 64) caps the distinct paths ever
///   indexed; once full a new path is refused (the caller full-scans).
#[derive(Debug, Default)]
struct PathIndex {
    /// `jsonpath → (canonical scalar value → node ids)` for equality lookups.
    by_value: HashMap<String, HashMap<String, Vec<String>>>,
    /// `jsonpath → node ids` for which the path resolves to ANY value (existence).
    present: HashMap<String, Vec<String>>,
}

impl PathIndex {
    /// Convert the live (HashMap) index into its durable, deterministic snapshot form
    /// (CONCEPT:MEDULLA-KG.storage.path-index-store). `stamp` is the source graph's OCC `version()` at persist time.
    /// The BTreeMap conversion normalizes key order so the persisted bytes are stable.
    fn to_persisted(
        &self,
        stamp: u64,
    ) -> medulla_graph_durable_tier::path_persist::PersistedPathIndex {
        let by_value = self
            .by_value
            .iter()
            .map(|(path, vals)| {
                (
                    path.clone(),
                    vals.iter()
                        .map(|(v, ids)| (v.clone(), ids.clone()))
                        .collect(),
                )
            })
            .collect();
        let present = self
            .present
            .iter()
            .map(|(path, ids)| (path.clone(), ids.clone()))
            .collect();
        medulla_graph_durable_tier::path_persist::PersistedPathIndex {
            by_value,
            present,
            stamp,
        }
    }

    /// Rehydrate a live (HashMap) index from its durable snapshot form (CONCEPT:MEDULLA-KG.storage.path-index-store).
    /// An empty snapshot yields the cold in-memory default, so a warm-start over an
    /// empty store is byte-for-byte the pre-MEDULLA-308 boot state.
    fn from_persisted(snap: &medulla_graph_durable_tier::path_persist::PersistedPathIndex) -> Self {
        let by_value = snap
            .by_value
            .iter()
            .map(|(path, vals)| {
                (
                    path.clone(),
                    vals.iter()
                        .map(|(v, ids)| (v.clone(), ids.clone()))
                        .collect(),
                )
            })
            .collect();
        let present = snap
            .present
            .iter()
            .map(|(path, ids)| (path.clone(), ids.clone()))
            .collect();
        PathIndex { by_value, present }
    }
}

/// Capability node types whose names/synonyms form the lexical gate vocabulary.
const CAPABILITY_NODE_TYPES: &[&str] = &[
    "Tool",
    "NativeTool",
    "Skill",
    "MCPServer",
    "Server",
    "BusinessCapability",
    "Resource",
];

/// A change notification (CONCEPT:MEDULLA-KG.compute.cdc-event-emit — GraphQL real subscriptions via CDC).
/// Emitted by [`GraphCore::mark_dirty`] (and the remote-change path) AFTER a
/// committed write, carrying the graph's post-write OCC `version`. A subscriber
/// re-resolves its live query when it observes a bump — the foundation for a push
/// GraphQL subscription (server-layer carrier) instead of poll-only.
#[derive(Debug, Clone)]
pub struct ChangeEvent {
    /// The graph this change belongs to (set on the notifier via
    /// [`ChangeNotifier::set_graph`]; empty when the core is unnamed, e.g. a fork).
    pub graph: String,
    /// The post-write OCC version ([`GraphCore::version`]), monotonic per core.
    pub version: u64,
}

/// A sink the change stream pushes [`ChangeEvent`]s to. The server implements this
/// over a Tokio channel (watch/mpsc); medulla-core itself stays runtime-free — NO tokio
/// dep is pulled here, so the default/Pi build is unaffected (Pi contract). An
/// implementation MUST NOT block (it runs inline on the write path): do only a
/// non-blocking notify (e.g. `watch::Sender::send`).
pub trait ChangeSink: Send + Sync {
    fn on_change(&self, event: &ChangeEvent);
}

/// Dependency-light change-notification fan-out (CONCEPT:MEDULLA-KG.compute.cdc-event-emit). A
/// `parking_lot`-guarded list of `Weak` sinks — NO new dependency (`parking_lot` is
/// already an medulla-core dep) and NO async runtime, so medulla-core's default build links
/// nothing extra and the tokio carrier lives in the server layer. The no-subscriber
/// path is a single relaxed atomic load, so `emit` stays OFF the write hot path
/// until something actually subscribes. Dropping the subscriber's `Arc`
/// unsubscribes (the notifier holds only a `Weak`, pruned on the next `emit`).
#[derive(Default)]
pub struct ChangeNotifier {
    graph: RwLock<String>,
    sinks: Mutex<Vec<std::sync::Weak<dyn ChangeSink>>>,
    active: std::sync::atomic::AtomicBool,
}

impl std::fmt::Debug for ChangeNotifier {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ChangeNotifier")
            .field("subscribers", &self.sinks.lock().len())
            .finish()
    }
}

impl ChangeNotifier {
    /// Name the graph these events belong to (set once when the core is registered).
    pub fn set_graph(&self, name: impl Into<String>) {
        *self.graph.write() = name.into();
    }

    /// Register a sink. The notifier keeps only a `Weak`, so the CALLER must retain
    /// the `Arc` for as long as it wants notifications — dropping it unsubscribes.
    pub fn subscribe(&self, sink: &std::sync::Arc<dyn ChangeSink>) {
        self.sinks.lock().push(std::sync::Arc::downgrade(sink));
        self.active
            .store(true, std::sync::atomic::Ordering::Release);
    }

    /// Are there any live subscribers? (Cheap relaxed load.)
    pub fn has_subscribers(&self) -> bool {
        self.active.load(std::sync::atomic::Ordering::Acquire)
    }

    /// Emit a change at `version` to every live sink, pruning dead `Weak`s. A no-op
    /// (single atomic load) when nothing has subscribed.
    pub fn emit(&self, version: u64) {
        if !self.active.load(std::sync::atomic::Ordering::Acquire) {
            return;
        }
        let event = ChangeEvent {
            graph: self.graph.read().clone(),
            version,
        };
        // Upgrade/prune under the subscriber mutex, then invoke callbacks after
        // releasing it. A slow sink no longer serializes subscribe/debug calls,
        // and a sink may safely subscribe another sink from its callback without
        // recursively deadlocking this notifier.
        let live = {
            let mut sinks = self.sinks.lock();
            let live: Vec<_> = sinks.iter().filter_map(std::sync::Weak::upgrade).collect();
            sinks.retain(|sink| sink.strong_count() > 0);
            if sinks.is_empty() {
                self.active
                    .store(false, std::sync::atomic::Ordering::Release);
            }
            live
        };
        for sink in live {
            sink.on_change(&event);
        }
    }
}

#[derive(Debug)]
pub struct GraphCore {
    pub topo: RwLock<Topology>,
    pub node_properties: DashMap<String, Arc<Vec<u8>>>,
    /// Property blobs for every ordered `(source, target)` pair, keyed by the pair
    /// and holding a `Vec` of ONE ENTRY PER PARALLEL EDGE (CONCEPT:MEDULLA-KG.compute.
    /// edge-write-read-model) — the topology graph is a real `petgraph` multigraph
    /// (`Topology::graph`), and this `Vec` is its property-storage sibling, ordinal-
    /// aligned with it (see `GraphCore::get_edges_page`'s `ordinal`).
    ///
    /// **This is deliberate, not an accident of implementation** — two established,
    /// independent uses both need more than one entry per pair:
    ///   1. **Distinct typed edges.** A pair may legitimately carry more than one
    ///      `relationship`-tagged edge at once (e.g. `PART_OF` AND a separately
    ///      asserted `SUPPORTS`) — `plain add_edge` never guards against this, and
    ///      most readers correctly treat each blob as an independent logical edge,
    ///      filtering by its own `relationship` field (`medulla-rdf::update::edge_rel`,
    ///      `medulla-plan::exec::rel_matches`, `mining`/`graphlearn`'s
    ///      `edge_matches_relation`, `GraphTxn::has_relationship_edge`).
    ///   2. **Bitemporal history.** `GraphTxn::invalidate_edge` / `supersede_edge`
    ///      NEVER delete — they close a matching entry's `valid_until`/`tx_to`
    ///      window in place and, for `supersede_edge`, push a new entry alongside
    ///      it. The prior and current state of one `relationship` therefore
    ///      legitimately coexist in the same `Vec`, selected by
    ///      `valid_from`/`valid_until`/`tx_from`/`tx_to`, exactly as
    ///      `medulla-plan::exec::live_at`/`Op::AsOf` already select among NODE property
    ///      history for the same four keys.
    ///
    /// **The defect this codebase actually had** was never the storage shape — it
    /// was that some readers picked ONE entry (`.first()`/`.last()`/`.next()`)
    /// without applying either selection rule above, so whichever entry a writer
    /// happened to push last (or first) silently shadowed the others for that
    /// reader. The measured, severe instance was reasoning materialisation
    /// relabeling an asserted edge (fixed by the connect-only guard,
    /// `pair_already_connected` in `medulla-compute::reasoning`, commit `28968274`);
    /// smaller instances (a CDC pre-image, an epistemic-projection bootstrap
    /// silently dropping a shadowed `GENERATED_BY`/`DERIVED_FROM` edge) are fixed
    /// alongside this note. A NEW reader over `edge_properties` must pick among
    /// multiple entries EXPLICITLY — by `relationship`, by bitemporal liveness, or
    /// both — never by Vec position.
    pub edge_properties: DashMap<(String, String), Vec<Arc<Vec<u8>>>>,
    pub ledger: Mutex<Vec<String>>,
    pub semantic_store: RwLock<medulla_semantic_index::semantic::SemanticStore>,
    /// Authoritative keyed shapes and ontology sources for this graph. The
    /// immutable core catalog and graph-local dynamic set are one snapshot value,
    /// so rollback, recovery and Raft installation cannot mix schema versions.
    schema_sources: RwLock<Arc<GraphSchemaSources>>,
    /// Rows a claim over this image does not pick: its caller may not read them. Only a staged
    /// image of one write holds any; it is no part of a snapshot.
    unclaimable: RwLock<std::collections::HashSet<String>>,
    /// Has this serving projection changed since its last observer pass? Starts
    /// `true` so a freshly created or loaded graph is observed once; authoritative
    /// durability is handled separately at each mutation commit.
    pub dirty: std::sync::atomic::AtomicBool,
    /// Monotonic write-version counter for optimistic concurrency control
    /// (CONCEPT:MEDULLA-KG.txn.occ-graph-core — OCC ACID transactions). Bumped once per COMMITTED write
    /// (every single-op/coalesced write via `mark_dirty`, and once per multi-op
    /// txn commit). A staged OCC transaction snapshots this at begin and re-checks
    /// it (plus the read-set node versions) under the commit lock; a concurrent
    /// inline/coalesced write that bumped it forces the txn to re-validate. Read
    /// cheaply via `version()`; never gates a read path.
    pub version: std::sync::atomic::AtomicU64,
    /// Change-notification fan-out (CONCEPT:MEDULLA-KG.compute.cdc-event-emit). `mark_dirty` (and the
    /// remote-change path) emit a [`ChangeEvent`] carrying the bumped `version`; a
    /// server-layer GraphQL subscription carrier subscribes to turn a poll-only
    /// subscription into a real push (re-resolve-on-change). Dep-light + off the hot
    /// path when there are no subscribers, so the default/Pi build is unaffected.
    changes: ChangeNotifier,
    /// Cached aho-corasick index of capability-node terms for the lexical
    /// classification gate (CONCEPT:MEDULLA-ORCH.routing.lexical-capability-escalation). Built lazily and reused while the
    /// node count is unchanged, so `match_ontology_terms` is ~µs per query
    /// instead of a full node scan. `None` until first use / after invalidation.
    ontology_index: RwLock<Option<OntologyTermIndex>>,
    /// Cached secondary label index (CONCEPT:MEDULLA-KG.compute.consult-lazy): `label → node ids` so
    /// `get_nodes_by_label` is an O(1) map lookup instead of a full DashMap scan
    /// that deserializes every node's properties. Built lazily on first label
    /// lookup and invalidated when a successful node write can affect labels — a property update can change a
    /// node's label without changing `node_count`, so this index must NOT key its
    /// validity on node count the way the ontology index does. `None` until first
    /// use / after invalidation. A node appears under every label it carries
    /// across `type`/`node_type`/`label`/`labels` (mirrors `get_nodes_by_label`).
    label_index: RwLock<Option<HashMap<String, Vec<String>>>>,
    /// Sorted node ids for the unlabeled keyset scan. Without this derived cache,
    /// every `MATCH (n) ... LIMIT k` page copied and sorted all N ids before
    /// returning k rows. It is built lazily from topology and invalidated with the
    /// other node-derived caches after a committed write, making warm pages
    /// O(log N + k) instead of O(N log N). Property bytes are never retained here.
    node_id_index: RwLock<Option<Vec<String>>>,
    /// Sorted `(source, target)` edge-key pairs for the keyset-paginated edge scan
    /// (CONCEPT:MEDULLA-KG.ingest.resets-socket-so-assimilation — the edge sibling of `node_id_index`'s unlabeled
    /// keyset scan). Without this derived cache, every `get_edges_page` call would
    /// re-collect and re-sort every edge key before returning one page. Built
    /// lazily on first `get_edges_page` call. Invalidated UNCONDITIONALLY on every
    /// committed write (both `mark_dirty` and `mark_dirty_preserving_indexes`,
    /// unlike the node-derived caches above) because a "pure edge batch" — the one
    /// case `mark_dirty_preserving_indexes` exists for — is exactly the case that
    /// changes this index; it cannot ride that node-only skip. Property bytes are
    /// never retained here — only the lightweight key pairs.
    edge_key_index: RwLock<Option<Vec<(String, String)>>>,
    /// Cached secondary PROPERTY index (CONCEPT:MEDULLA-KG.query.concept-12): for each indexed
    /// property key, a `value → node ids` map so `nodes_by_property(key, value)`
    /// is an O(1) map lookup instead of a full DashMap scan that deserializes
    /// every node's properties (the perf win behind SQL `WHERE prop = 'x'`
    /// predicate pushdown in medulla-query). The set of indexed keys is BOUNDED and
    /// demand-driven: a key is indexed on its FIRST `nodes_by_property` call and
    /// then cached, up to `MEDULLA_MAX_INDEXED_PROPERTIES` keys (default
    /// 32); keys named in `MEDULLA_INDEXED_PROPERTIES` (comma-separated)
    /// are pre-seeded on first use. Indexing every key would be unbounded memory,
    /// hence the cap. Invalidated when a successful node write touches a covered
    /// key (or has unknown scope), so it never serves a
    /// stale view across a mutation (a property write can change an indexed value
    /// without changing `node_count`, so validity must NOT key on node count).
    /// `None` until first use / after invalidation; the inner map only ever holds
    /// the keys demanded so far.
    property_index: RwLock<Option<PropertyIndex>>,
    /// Cached inverted JSONPath path-index (CONCEPT:MEDULLA-KG.compute.json-deep-indexing — document/JSON deep
    /// indexing): `jsonpath → value → ids` (equality/`->>`) + `jsonpath → ids`
    /// (existence/`@>` selectivity), so a deep JSON filter is index-accelerated
    /// instead of a full node scan. Bounded + demand-driven exactly like
    /// `property_index`, and invalidated when a node write can affect a covered path —
    /// a JSON write can change a nested value without changing `node_count`, so
    /// validity must NOT key on node count. `None` until first use / after
    /// invalidation.
    path_index: RwLock<Option<PathIndex>>,
    /// Durable persistence for the JSONPath path-index (CONCEPT:MEDULLA-KG.storage.path-index-store). When a store
    /// is attached (a persist dir is configured), the demand-driven `path_index` is
    /// written through on each (re)build and rehydrated at boot via
    /// [`GraphCore::rehydrate_path_index`], so a restart skips the full node rescan the
    /// MEDULLA-084 build would otherwise pay on the first JSON filter after a cold start.
    /// The seam is a dep-free trait object (the redb impl is feature-gated), so the
    /// default/Pi build links nothing extra. `None` (the default) ⇒ the path-index is
    /// fully in-memory and every write-through is a no-op — the pre-MEDULLA-308 behavior.
    path_index_store:
        RwLock<Option<Arc<dyn medulla_graph_durable_tier::path_persist::PathIndexPersistence>>>,
    /// The unified secondary-index registry/seam (CONCEPT:AU-KG.retrieval.architecture-report). Owns the
    /// `SecondaryIndex` descriptors (label, property, + discoverable vector /
    /// ontology) so a planner consults ONE registry — `index_for(predicate)` /
    /// `descriptors_for_column(col)` — instead of bespoke per-index checks. The
    /// label/property CACHES still live in the fields above (lazy + selectively
    /// invalidated); the manager only routes, so their behavior is unchanged. The
    /// registry is fixed for the graph's lifetime ⇒ no interior locking needed.
    index_manager: crate::index::IndexManager,
    /// Read-through into the durable tier on a RAM MISS (CONCEPT:MEDULLA-KG.storage.read-through-seam-exercised). Set
    /// only under redb-AUTHORITATIVE mode, where a node may have been evicted from
    /// RAM once it is durable in redb. On a node-property miss the read path
    /// consults this to serve the evicted node's stored blob, so eviction can bound
    /// memory WITHOUT making the node unreadable. `None` (the default, and always
    /// off authoritative mode) means a miss is a genuine absence — behavior is then
    /// byte-for-byte unchanged. See `medulla_graph_durable_tier::read_through`.
    read_through: RwLock<Option<Arc<dyn medulla_graph_durable_tier::read_through::ReadThrough>>>,
    /// Bloom-filter guard on the `read_through` NEGATIVE-lookup path
    /// (CONCEPT:MEDULLA-KG.storage.bloom-negative-lookup-guard): populated on every
    /// `AddNode` and on every full/complete node-set (re)materialization, so a
    /// RAM miss for a node id that was NEVER seen skips the blocking redb
    /// point-read entirely. `RwLock` because the filter is replaced wholesale
    /// (resized) on a full re-materialization (`replace_snapshot`); ordinary
    /// inserts only need the read guard (bit words are `AtomicU64`). See
    /// `medulla_graph_durable_tier::bloom`.
    node_bloom: RwLock<medulla_graph_durable_tier::bloom::NodeBloomFilter>,
    /// Whether `node_bloom` currently reflects the COMPLETE known durable node-id
    /// set for this graph (as opposed to only the ids added so far in a
    /// paged-lazy-open still in progress — CONCEPT:MEDULLA-KG.sharding.paged-lazy-open).
    /// While `false`, `read_through_get` never consults the filter (falls
    /// through to the original always-read behavior), so a not-yet-paged-in
    /// node can never be mistaken for a genuine absence. Set by the registry on
    /// a full/eager load and on the final page of a paged-lazy open; also set by
    /// `replace_snapshot`, which always rebuilds the filter from a COMPLETE
    /// node set.
    bloom_complete: std::sync::atomic::AtomicBool,
    names_policy: std::sync::atomic::AtomicBool,
    /// Version stamps for the lazy node-derived indexes (CONCEPT:MEDULLA-KG.storage.incremental-index-stamp,
    /// W1.6/P7). Each records the graph `version()` through which its index's CONTENTS have been
    /// maintained (built or incrementally updated by `maintain_indexes`). `mark_dirty` drops an
    /// index only when its stamp is STALE relative to the write's new version — so a write whose
    /// maintenance step already brought the index current (an ADD/REMOVE incrementally applied to
    /// the postings, rather than a full rebuild) is PRESERVED, while a write that bypassed
    /// maintenance (leaving a stale stamp) still invalidates. Stamps are read + written under
    /// each index's own `RwLock`, so the stamp and its index contents move atomically.
    index_stamps: IndexStamps,
    /// Count of FULL rebuilds of the node-derived label / property / JSONPath indexes
    /// (CONCEPT:MEDULLA-KG.storage.incremental-index-stamp, W1.6/P7 — the "rebuild count under continuous
    /// ingest ~0" metric). Incremented once per `build_label_index` / `build_property_value_map` /
    /// `build_json_path_maps` — the O(V) scans W1.6 replaced with per-write incremental posting
    /// maintenance. Under continuous ingest this stays ~1 (the initial warm build) instead of
    /// growing one-per-write. Observability only; never on a read hot path.
    index_rebuilds: std::sync::atomic::AtomicU64,
    /// Dependency clock for the result cache's dependency-scoped invalidation
    /// (CONCEPT:MEDULLA-KG.coordination.dependency-scoped-cache-invalidation, W1.6/P7, feature `result-cache`).
    /// A write bumps only the label / key / node / edge dimensions it touched; a cached result
    /// survives every write disjoint from the query's dependency set. See `crate::dep_scope`.
    /// `Arc`-wrapped (not a bare value) so [`Self::analysis_snapshot_versioned`] can hand a
    /// SHARED, live handle to it into a [`ProjectionScope`] riding along on a [`GraphView`] —
    /// the same continuously-fed clock instance, not a fork of its state — letting `medulla-query`'s
    /// GDS procedures (which see only `&GraphView`, never the lock-bearing `GraphCore`) validate
    /// a named graph projection against it (CONCEPT:MEDULLA-KG.query.named-graph-projection-catalog,
    /// W4.5/N5). Every existing accessor/call site is unaffected: `&DepClock` methods take
    /// `&self` (interior mutability throughout), so they resolve through the `Arc` via ordinary
    /// auto-deref with no call-site changes.
    #[cfg(feature = "result-cache")]
    dep_clock: Arc<medulla_query_cache::dep_scope::DepClock>,
    /// Version-keyed query-RESULT cache (CONCEPT:MEDULLA-KG.coordination.distributed-cache-coherence, feature `result-cache`).
    /// Caches the serialized bytes of a read query (`Sql`/`Cypher`/`Sparql`/
    /// `UnifiedQuery`) keyed by `(query-hash, version())`. A repeated identical query
    /// on an UNCHANGED graph hits; any write bumps `version` so the next lookup keys
    /// on a new version and misses (recompute) — staleness is impossible by
    /// construction. Bounded LRU, pure-Rust, so it folds into the lean Pi tier.
    #[cfg(feature = "result-cache")]
    result_cache: medulla_query_cache::result_cache::ResultCache,
    /// Named graph-projection catalog (CONCEPT:MEDULLA-KG.query.named-graph-projection-catalog, W4.5 /
    /// N5, feature `result-cache`) — the `gds.graph.project`-equivalent: a materialized
    /// projection an algorithm re-runs against without re-scanning the graph, invalidated via
    /// [`Self::dep_clock`] (reused, not duplicated). `Arc`-wrapped for the SAME reason as
    /// `dep_clock`: shared into a [`GraphView`]'s [`ProjectionScope`] so `medulla-query`'s `gds.*`
    /// procedures can populate/consult it. See `crate::projection_catalog`.
    #[cfg(feature = "result-cache")]
    graph_projections: Arc<medulla_query_cache::projection_catalog::ProjectionCatalog>,
    /// D-OP-1 / D-OB-20 — bounded per-actor cache of `GraphReadAuthority::project_core`'s
    /// RLS projection, invalidated by `version` advancing. See
    /// `crate::rls_projection_cache` for the full rationale (mirrors the
    /// invalidate-on-version-change idiom `ontology_index`/`label_index` already use,
    /// extended to be per-actor). Only ever populated/consulted from the
    /// `security`-gated half of `project_core` (`src/server/access.rs`).
    #[cfg(feature = "security")]
    rls_projection_cache: crate::rls_projection_cache::ProjectionCache,
    /// perf/cold-query-floor-analysis (UNCOMPILED proposal, not yet wired into any
    /// caller) — bounded per-actor cache of the RLS-FILTERED `GraphView`
    /// `Method::CypherQuery`'s cache-miss path would build, sibling of
    /// `rls_projection_cache` immediately above (same invalidate-on-version-change +
    /// whole-image `generation` idiom) but holding the lighter-weight `GraphView`
    /// instead of a second whole `GraphCore`. See `crate::rls_view_cache`.
    #[cfg(feature = "security")]
    rls_view_cache: crate::rls_view_cache::FilteredViewCache,
    /// On a copy made for one reader: `GraphView::kept_until_ms` of the view it was made from.
    pub kept_until_ms: Option<u64>,
    /// On such a copy: `GraphView::hidden_units` of that view.
    pub hidden_units: usize,
    /// On such a copy: `GraphView::tenant_reach` of that view.
    pub tenant_reach: Option<Arc<std::collections::BTreeSet<String>>>,
    /// perf/row-visibility-index: cached `node_id -> RowVisibility` for every
    /// currently-live node, mirroring `label_index`'s exact shape and idiom
    /// (`RwLock<Option<HashMap<..>>>`, built lazily via [`Self::live_visibility_index`]
    /// / [`Self::build_visibility_index`], stamped via `index_stamps.visibility`,
    /// dropped by [`Self::invalidate_indexes`] / [`Self::invalidate_node_indexes_if_stale`]
    /// exactly like the other node-derived caches) — EXCEPT this one is also
    /// incrementally MAINTAINED on every add/remove/RLS-key-touching update
    /// (`Self::visibility_index_set`/`Self::visibility_index_remove`, called from
    /// `Self::invalidate_indexes_for_change`), so once warm it never needs a full
    /// rebuild again under continuous ingest — only the ONE node a write actually
    /// touched is re-decoded. This is what makes the FIRST query after a write-driven
    /// `FilteredViewCache`/`rls_projection_cache` invalidation (`crate::rls_view_cache`,
    /// `crate::rls_projection_cache` — both amortize the FILTERED result across
    /// queries, not the per-node decode itself) cheap too: `IsolationLayer::can_see_node`
    /// consults a per-snapshot copy of this map (`GraphView::visibility_index`,
    /// captured by `Self::live_visibility_index` at snapshot time) as an O(1) lookup
    /// instead of re-running `crate::isolation::row_visibility`'s full bounded
    /// msgpack decode over every node in the graph. Every entry is produced by
    /// calling that SAME function on the node's raw blob — this index never
    /// reimplements or approximates the RLS decode, only memoizes it — so a warm
    /// lookup is byte-for-byte identical to what a cold decode of the same blob
    /// would have produced. Gated by `security` (the only build where
    /// `crate::isolation::RowVisibility` exists at all).
    #[cfg(feature = "security")]
    visibility_index: RwLock<Option<HashMap<String, crate::rls::RowVisibility>>>,
    /// perf/row-visibility-index: count of FULL rebuilds of `visibility_index`
    /// (the row-visibility sibling of [`Self::index_rebuilds`], kept separate so
    /// this new index's own "rebuild count under continuous ingest ~1" signal is
    /// never conflated with the pre-existing label/property/path counter). Never on
    /// a read hot path — observability only.
    #[cfg(feature = "security")]
    visibility_index_rebuilds: std::sync::atomic::AtomicU64,
    /// A18 TBox/ABox RLS distinction (BUG A3, 2026-08-12): reverse index counting
    /// LIVE ontology schema-defining triples per node id — `iri -> count of
    /// live schema-defining triples`. A node is TBox (schema-exempt from
    /// row-level default-deny, `medulla_graph_core::rls::RLS_SCHEMA_KEY`'s
    /// reasoning) iff its count here is `> 0`, DERIVED fresh on every read via
    /// [`Self::is_schema_node`] — never cached as a settable property flag on
    /// the node itself. `medulla-rdf`'s SPARQL UPDATE insert/delete path
    /// ([`Self::mark_schema_ref`]/[`Self::unmark_schema_ref`]) maintains this
    /// in the SAME mutation as the triple write/delete, so an axiom's deletion
    /// makes its IRI revert to ordinary ABox default-deny automatically — there
    /// is no separate "clear the marker" step to forget. Previously this crate
    /// stamped a `_schema: true` PROPERTY on the node at insert time and never
    /// cleared it on delete: an IRI once used as a schema term and later
    /// repurposed as an ABox individual stayed permanently schema-visible.
    /// Bounded by the number of LIVE schema triples (ontology size), not graph
    /// size — cheap even on a large ABox.
    ///
    /// **KNOWN GAP (2026-08-12), found during A3 end-to-end verification:**
    /// this field is IN-MEMORY ONLY — it is NOT one of [`GraphSnapshot`]'s
    /// fields, unlike `ledger` (its closest analogue: also
    /// process-observability, also carried in full on every snapshot). The
    /// mutation gateway's staged-commit pipeline
    /// (`medulla_server::mutation::commit_mutation_body`) executes a write against an
    /// ISOLATED `GraphCore` built fresh via [`Self::from_snapshot`], then
    /// durably commits and publishes the result back to the LIVE core via
    /// [`Self::prepare_snapshot_publish`]/[`Self::replace_snapshot`] — a
    /// wholesale `GraphSnapshot` replace. Because `schema_refs` is absent
    /// from that struct, `mark_schema_ref`/`unmark_schema_ref` calls made
    /// against the STAGED image (e.g. `medulla_rdf::mapping::load_triples`/
    /// `medulla_rdf::update::remove_triples` invoked via the native
    /// `Method::AddTriples`/`Method::RemoveTriples` wire methods, which ARE
    /// gateway-routed this way) never reach the live, servable core — a
    /// silent no-op, confirmed via direct instrumentation of
    /// `access::build_projection` while writing this fix's regression test.
    /// The mechanism (mark/unmark/`is_schema_node`/`filter_view`
    /// consultation) IS correct in isolation and IS correctly wired for the
    /// pgwire `SPARQL UPDATE INSERT DATA` cross-modal seam specifically,
    /// because THAT commit path
    /// (`medulla_wire::wire::WireSession::commit_txn_state` →
    /// `medulla_h_txn::txn::commit_cross_modal_txn`) mutates the live core
    /// directly rather than staging through a throwaway `GraphCore` +
    /// `GraphSnapshot` round-trip. Closing this gap for the gateway-routed
    /// paths needs `schema_refs` added to `GraphSnapshot` (a
    /// `#[serde(deny_unknown_fields)]`, `GRAPH_SNAPSHOT_SCHEMA_VERSION`-
    /// gated durable format this crate's own docs call "strict... the
    /// mandatory version and unknown-field rejection prevent a partial or
    /// differently shaped image from being accepted as current") plus the
    /// matching capture/restore in [`Self::snapshot`]/[`Self::replace_snapshot`]
    /// — a durable-schema migration, deliberately NOT attempted here: it is
    /// a materially larger, higher-blast-radius change (the durable format
    /// used by every existing redb-backed deployment) than this fix's scope,
    /// and belongs in its own reviewed change.
    schema_refs: DashMap<String, u64>,
    /// Prior node images by version (MEDULLA-DECISION-ENGINE-R121.2): the one source
    /// for reading a node as of a recorded graph version.
    node_history: NodeHistory,
    /// The wall-clock instant each version became visible (MEDULLA-FEDERATED-QUERY-R078.7).
    version_commits: VersionCommitLog,
    /// The rows written per version, held while a [`WriteWatch`] asks for them.
    write_log: write_watch::WriteLog,
    /// BUG A1 follow-up (2026-08-12): count of ledger entries permanently
    /// dropped from the FRONT of [`Self::ledger`] over this `GraphCore`
    /// instance's lifetime, by [`Self::push_ledger`]'s drop-oldest-half cap.
    /// `ledger` is an in-memory, ephemeral, 100k-entry ring — NOT a durable
    /// change log — so exceeding the cap, a cold-tenant idle offload/
    /// hibernate/rehydrate cycle, an eviction, or a process restart can all
    /// empty or truncate it while the underlying mutations stay durably
    /// committed in redb. This counter is the 0-based sequence of the OLDEST
    /// entry the ledger can currently vouch for (`Self::ledger_watermark`) —
    /// exposed on every `GetLedger` response so a caller can DETECT
    /// truncation across reads (watermark increased) instead of inferring
    /// completeness from a merely-nonzero read.
    ledger_dropped_total: std::sync::atomic::AtomicU64,
    /// How often rows left memory while the durable tier kept them ([`Self::note_eviction`]),
    /// and up to which of these times all rows are back. The version does not say so.
    evictions: std::sync::atomic::AtomicU64,
    evictions_reloaded: std::sync::atomic::AtomicU64,
    /// How often this graph was copied whole ([`Self::whole_copies`]).
    whole_copies: std::sync::atomic::AtomicU64,
    /// Bounded-index caps and eager seeds, read once at construction (MEDULLA-CONTRACT-R076.1).
    index_policy: IndexPolicy,
}

impl Default for GraphCore {
    fn default() -> Self {
        Self::new()
    }
}

/// The immutable inputs of one [`GraphCore::broker_claim_delivery`] call, bundled
/// so the validate/stamp/encode stages can be split out of a single 8-argument
/// method without threading the same eight values through each of them.
#[cfg(feature = "broker")]
struct BrokerClaimRequest<'a> {
    node_id: &'a str,
    queue: &'a str,
    group: &'a str,
    consumer: &'a str,
    expected_status: &'a str,
    expected_lease_until: Option<u64>,
    now_ms: u64,
    lease_ms: u64,
}

/// The result of resolving a delivery tag through its O(1) reverse-lookup node.
#[cfg(feature = "broker")]
enum BrokerTagOwner {
    /// The lookup is live, well-typed, and owned by the caller.
    Owned {
        lookup_id: String,
        node_id: String,
        queue: String,
    },
    /// The tag does not address a delivery this caller may fence. A stale or
    /// wrong-typed lookup has already been retired; an owner mismatch has NOT
    /// been (the live lookup belongs to somebody else).
    Rejected,
}

/// How a message row stands relative to the delivery tag being fenced.
#[cfg(feature = "broker")]
enum BrokerClaimLiveness {
    /// Claimed, carrying this exact tag, and owned by the caller.
    Live,
    /// Not claimed, or carrying a different (newer) tag — the lookup is stale.
    Stale,
    /// The live claim belongs to another consumer.
    NotOwner,
}

/// Everything a validated broker claim will write, encoded up front. Built with
/// READ-ONLY access to the transaction, so a rejected claim never mutates.
#[cfg(feature = "broker")]
struct BrokerClaim {
    counter_id: String,
    lookup_id: String,
    /// The prior generation's reverse-lookup tag, retired before the new one lands.
    prior_tag: Option<i64>,
    counter_blob: Vec<u8>,
    message_blob: Vec<u8>,
    lookup_blob: Vec<u8>,
    /// The stamped message row returned to the caller.
    message_value: serde_json::Value,
}

/// Write transaction over a [`GraphCore`]: holds the topology write lock for its
/// lifetime and borrows the property maps + ledger. All mutations run through it,
/// so a sequence of mutations under one `txn()` is atomic w.r.t. other topology
/// writers (and excludes graph-traversal readers) for the transaction's duration.
/// Property writes still go through the DashMap (lock-free per key) but are ordered
/// by the held topology guard for structural consistency. (Phase C-B)
pub struct GraphTxn<'a> {
    pub topo: RwLockWriteGuard<'a, Topology>,
    node_properties: &'a DashMap<String, Arc<Vec<u8>>>,
    edge_properties: &'a DashMap<(String, String), Vec<Arc<Vec<u8>>>>,
    ledger: &'a Mutex<Vec<String>>,
    /// Read-guard access to `GraphCore::node_bloom` (CONCEPT:MEDULLA-KG.storage.bloom-negative-lookup-guard) —
    /// `add_node` records every id it inserts, lock-free (`fetch_or` on `AtomicU64`
    /// words) under a shared read guard.
    node_bloom: &'a RwLock<medulla_graph_durable_tier::bloom::NodeBloomFilter>,
    /// Shared with `GraphCore::ledger_dropped_total` (BUG A1 follow-up) — every
    /// PRODUCTION ledger write goes through `Self::push_ledger`, which applies
    /// the cap + drop-accounting policy via `push_ledger_impl`.
    ledger_dropped_total: &'a std::sync::atomic::AtomicU64,
    /// Shared with `GraphCore::node_history`: every node replacement or removal
    /// records its prior image here before it writes.
    node_history: &'a NodeHistory,
    names_policy: &'a std::sync::atomic::AtomicBool,
}

/// Whether any property blob recorded on edge `source_id -> target_id` declares
/// `relationship`. The crate's one answer to that question: both the write transaction
/// and the store read through it, so a change to the edge-property encoding has one site.
fn edge_declares_relationship(
    edge_properties: &DashMap<(String, String), Vec<Arc<Vec<u8>>>>,
    source_id: &str,
    target_id: &str,
    relationship: &str,
) -> bool {
    edge_properties
        .get(&(source_id.to_string(), target_id.to_string()))
        .is_some_and(|blobs| {
            blobs
                .iter()
                .any(|blob| core_scene::relationship_blob_matches(blob, relationship))
        })
}

/// Result of an owner-fenced delivery-tag nack transition.
#[cfg(feature = "broker")]
#[derive(Debug, Clone, PartialEq)]
pub enum BrokerNackTransition {
    /// The lookup/message was missing, stale, or owned by another consumer.
    Absent,
    /// The current delivery was atomically returned to the pending pool.
    Requeued,
    /// The current delivery was atomically removed and may now be dead-lettered.
    Terminal {
        node_id: String,
        queue: String,
        properties: serde_json::Value,
    },
}

fn decode_property_value(
    bytes: &[u8],
) -> Result<serde_json::Value, medulla_types::msgpack::MsgpackValidationError> {
    medulla_types::msgpack::decode_property_value(bytes)
}

/// The singular property fields a node blob carries its label under. Writers
/// store `node_type` (the AU/connector and Cypher `CREATE` convention) or
/// `type` (engine-internal rows); the label index, Cypher and GraphQL match
/// all three, so every label reader must use this one list.
pub const NODE_LABEL_KEYS: [&str; 3] = ["type", "node_type", "label"];

/// True when the decoded node property object carries `label` under any of
/// [`NODE_LABEL_KEYS`] or in its multi-valued `labels` array — the SAME label
/// set [`labels_of`] files into the label index, without allocating. The plan
/// executor's label `Scan` uses this so a Scan sees exactly the nodes a label
/// index lookup sees (spec: MEDULLA-FEDERATED-QUERY-R022.1).
pub fn node_carries_label(val: &serde_json::Value, label: &str) -> bool {
    val.as_object()
        .is_some_and(|props| props_carry_label(props, label))
}

/// [`node_carries_label`] over an already-decoded property map, for readers
/// (the incremental circuit's `Scan`) that hold the map rather than a value.
pub fn props_carry_label(props: &serde_json::Map<String, serde_json::Value>, label: &str) -> bool {
    NODE_LABEL_KEYS
        .iter()
        .any(|key| props.get(*key).and_then(|v| v.as_str()) == Some(label))
        || props
            .get("labels")
            .and_then(|v| v.as_array())
            .is_some_and(|labels| labels.iter().any(|x| x.as_str() == Some(label)))
}

/// The label set a node carries, read from EXACTLY the fields `build_label_index` /
/// `get_nodes_by_label` match — `type` / `node_type` / `label` (scalar) plus every entry of the
/// multi-valued `labels` array — so the incremental label-index maintainers (W1.6/P7,
/// CONCEPT:MEDULLA-KG.storage.incremental-index-stamp) file/unfile a node under the SAME labels the full
/// scan would. Duplicates are possible (a node repeating a value across fields) and are collapsed
/// by the sorted-set posting invariant `insert_sorted` keeps.
fn labels_of(val: &serde_json::Value) -> Vec<String> {
    let mut out = Vec::new();
    for key in NODE_LABEL_KEYS {
        if let Some(label) = val.get(key).and_then(|v| v.as_str()) {
            out.push(label.to_string());
        }
    }
    if let Some(arr) = val.get("labels").and_then(|v| v.as_array()) {
        for x in arr {
            if let Some(label) = x.as_str() {
                out.push(label.to_string());
            }
        }
    }
    out
}

/// Whether any graph of this process ever stored a row that names a query policy.
pub static ANY_POLICY: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
fn note_policy(names_policy: &std::sync::atomic::AtomicBool, row: &[u8]) {
    if memchr::memmem::find(row, b"QueryPolicy").is_some() {
        ANY_POLICY.store(true, std::sync::atomic::Ordering::Release);
        names_policy.store(true, std::sync::atomic::Ordering::Release);
    }
}

/// Insert `id` into a SORTED, deduplicated posting Vec in place (W1.6/P7 incremental index
/// maintenance), preserving the sort + no-duplicate invariant every posting build establishes (so
/// `collect_by_label`'s keyset paging and `nodes_by_properties`' two-pointer intersection stay
/// correct). A no-op when `id` is already present.
fn insert_sorted(ids: &mut Vec<String>, id: &str) {
    if let Err(pos) = ids.binary_search_by(|x| x.as_str().cmp(id)) {
        ids.insert(pos, id.to_string());
    }
}

/// Remove `id` from a SORTED posting Vec in place (W1.6/P7). A no-op when `id` is absent.
fn remove_sorted(ids: &mut Vec<String>, id: &str) {
    if let Ok(pos) = ids.binary_search_by(|x| x.as_str().cmp(id)) {
        ids.remove(pos);
    }
}

/// Accumulate a node's labels + top-level property keys into a write footprint (W1.6/P7,
/// feature `result-cache`) so the dependency clock bumps exactly the dimensions this node's
/// add/remove/update touched.
#[cfg(feature = "result-cache")]
fn collect_dep_footprint(
    fp: &mut medulla_query_cache::dep_scope::WriteFootprint,
    val: &serde_json::Value,
) {
    fp.labels.extend(labels_of(val));
    if let Some(obj) = val.as_object() {
        fp.keys.extend(obj.keys().cloned());
    }
}
