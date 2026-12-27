// CONCEPT:MEDULLA-KG.compute.graph-compute-engine - Core Graph Storage Module
//
// Core petgraph DiGraph CRUD operations, node/edge storage,
// serialization, ledger, and repository parsing.

use aho_corasick::{AhoCorasick, MatchKind};
use dashmap::DashMap;
use medulla_graph_schema_sources::GraphSchemaSources;
use parking_lot::{Mutex, RwLock};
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
pub use core_readthrough::StoredRow;
mod core_scene;
mod core_schema_analysis;
mod core_state;
mod image;
pub use image::{Image, ImageRef, TopologyWrite, Vectors};
mod index_policy;
pub use index_policy::IndexPolicy;
mod core_stream_enqueue;
#[cfg(any(test, feature = "test-support"))]
pub mod core_test_access;
mod core_trajectory;
mod node_history;
mod rights_mark;
mod rows;
mod rows_image;
mod snapshot;
pub use snapshot::WritesSeen;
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
    /// The rows with what was built from them. A whole new image takes the place of the one before
    /// in one step (MEDULLA-DURABLE-KERNEL-R064.10).
    images: Arc<image::Images>,
    /// The vectors of those rows.
    pub semantic_store: image::Vectors,
    pub ledger: Mutex<Vec<String>>,
    /// Rows a claim over this image does not pick: its caller may not read them. Only a staged
    /// image of one write holds any; it is no part of a snapshot.
    unclaimable: RwLock<std::collections::HashSet<String>>,
    /// Has this serving projection changed since its last observer pass? Starts
    /// `true` so a freshly created or loaded graph is observed once; authoritative
    /// durability is handled separately at each mutation commit.
    pub dirty: std::sync::atomic::AtomicBool,
    /// Change-notification fan-out (CONCEPT:MEDULLA-KG.compute.cdc-event-emit). `mark_dirty` (and the
    /// remote-change path) emit a [`ChangeEvent`] carrying the bumped `version`; a
    /// server-layer GraphQL subscription carrier subscribes to turn a poll-only
    /// subscription into a real push (re-resolve-on-change). Dep-light + off the hot
    /// path when there are no subscribers, so the default/Pi build is unaffected.
    changes: ChangeNotifier,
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
    names_policy: std::sync::atomic::AtomicBool,
    /// Count of FULL rebuilds of the node-derived label / property / JSONPath indexes
    /// (CONCEPT:MEDULLA-KG.storage.incremental-index-stamp, W1.6/P7 — the "rebuild count under continuous
    /// ingest ~0" metric). Incremented once per `build_label_index` / `build_property_value_map` /
    /// `build_json_path_maps` — the O(V) scans W1.6 replaced with per-write incremental posting
    /// maintenance. Under continuous ingest this stays ~1 (the initial warm build) instead of
    /// growing one-per-write. Observability only; never on a read hot path.
    index_rebuilds: std::sync::atomic::AtomicU64,
    /// On a copy made for one reader: `GraphView::kept_until_ms` of the view it was made from.
    pub kept_until_ms: Option<u64>,
    /// On such a copy: `GraphView::hidden_units` of that view.
    pub hidden_units: usize,
    /// On such a copy: `GraphView::tenant_reach` of that view.
    pub tenant_reach: Option<Arc<std::collections::BTreeSet<String>>>,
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
    /// The mark of the graph this image is a working copy of, from before it was read.
    carried_rights: std::sync::OnceLock<Option<String>>,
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
    pub topo: TopologyWrite,
    /// The image whose structure is locked. The graph shows no other one meanwhile.
    image: Arc<Image>,
    ledger: &'a Mutex<Vec<String>>,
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
