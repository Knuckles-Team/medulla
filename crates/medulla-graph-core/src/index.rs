// CONCEPT:MEDULLA-KG.storage.index-manager-seam — the unified IndexManager seam.
//
// Today the engine's secondary indexes are each bolted ad-hoc onto `GraphCore`:
// the lazy LABEL index (CONCEPT:MEDULLA-KG.compute.consult-lazy), the demand-driven PROPERTY equality
// index (CONCEPT:MEDULLA-KG.query.concept-12), the ontology aho-corasick term index (CONCEPT:MEDULLA-ORCH.routing.lexical-capability-escalation),
// and the medulla-ann vector index (the `SemanticStore`). Each is rebuilt-on-mutation
// via `version()`/`mark_dirty`, and every pushdown consumer (medulla-query's
// `NodesTableProvider`, medulla-plan's Filter leg) has to know each one individually.
//
// This module introduces ONE registry/seam over those indexes:
//
//   * [`SecondaryIndex`] — the common trait every secondary index implements:
//     `kind`, `descriptor` (what it covers, for a planner), `covers(predicate)`,
//     `lookup(core, predicate)`, `invalidate(core)`.
//   * [`IndexManager`] — owns the registered indexes and answers the two questions
//     a planner asks: "which index covers this predicate?" ([`IndexManager::index_for`])
//     and "what indexes cover column X?" ([`IndexManager::descriptors_for_column`]).
//
// CRITICAL — behavior preservation. The LABEL and PROPERTY indexes keep their
// EXISTING cached state on `GraphCore` (the `label_index` / `property_index`
// `RwLock<Option<…>>` cells) and their EXACT lazy-build + `mark_dirty`
// invalidation semantics. The trait impls here are thin descriptors that route
// to the same `GraphCore` methods (`get_nodes_by_label`, `nodes_by_property`),
// so label/property perf and their tests are untouched — the manager is the
// registry/routing seam, NOT a relocation of the cache storage.
//
// The HNSW / medulla-ann vector index and the aho-corasick ontology index stay where
// they live (`compute::semantic` / the `ontology_index` cell) but are made
// DISCOVERABLE here via a descriptor so a planner can enumerate them — they are
// registered as `lookup`-less (a `Predicate`-based equality `lookup` is not their
// shape; they serve kNN / lexical scans through their own surfaces).
//
// ── Extension point (text G4 / spatial G5 / time F) ──────────────────────────
// Adding a new index TYPE is a closed, three-step change that does NOT touch the
// manager core:
//   1. add a variant to [`IndexKind`] (and, if it answers a new predicate shape,
//      a variant to [`Predicate`]);
//   2. implement [`SecondaryIndex`] for the new index (its own cache + lazy build,
//      invalidated off `mark_dirty`/`version()` like the others);
//   3. `register` an instance in [`IndexManager::with_default_indexes`].
// `index_for`/`descriptors_for_column`/`invalidate_all` iterate the registry
// generically, so they pick the new index up with no edit. See `docs/`.

use std::sync::atomic::{AtomicBool, Ordering};

use parking_lot::RwLock;

use crate::graph::GraphCore;

mod lifecycle;
mod manifest;
mod server_maintenance;
pub use manifest::{IndexCompletenessCursor, IndexManifest, IndexValidity};
use medulla_index_types::managed_index::ManagedIndexStatus;
use server_maintenance::{maintain_server_index, record_server_index_step};

mod change_set;
pub use change_set::{ChangeSet, EdgeChange, EdgeRels, NodeChange, PreparedDelta};

/// Why a secondary index could not maintain a delta (CONCEPT:MEDULLA-KG.storage.index-manager-seam).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum IndexError {
    /// Incremental maintenance failed. The index is marked stale and excluded from
    /// planner selection until explicit recovery rebuilds it.
    Failed(String),
}

impl std::fmt::Display for IndexError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            IndexError::Failed(e) => write!(f, "index delta failed: {e}"),
        }
    }
}

impl std::error::Error for IndexError {}

/// Per-batch maintenance tally returned by [`IndexManager::commit_batch`] — how
/// many registered indexes applied their delta vs became stale. Mainly for the
/// seam's tests / in-process diagnostics.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct BatchMaintenance {
    pub deltas_applied: usize,
    pub failures: usize,
}

/// The kind of a secondary index. New index types (text, spatial, time) add a
/// variant here without touching the manager core (extension point above).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IndexKind {
    /// Lazy `label → node ids` map (CONCEPT:MEDULLA-KG.compute.consult-lazy).
    Label,
    /// Bounded, demand-driven `key → value → node ids` equality index
    /// (CONCEPT:MEDULLA-KG.query.concept-12).
    Property,
    /// aho-corasick capability-term lexical index (CONCEPT:MEDULLA-ORCH.routing.lexical-capability-escalation). Discoverable;
    /// served through its own `match_ontology_terms` surface, not equality lookup.
    Ontology,
    /// HNSW / medulla-ann vector index (the `SemanticStore`). Discoverable; served
    /// through kNN, not equality lookup.
    Vector,
    /// Server-layer medulla-text Tantivy BM25 full-text index (CONCEPT:MEDULLA-KG.storage.incremental-text).
    /// Content-derived; served through its own BM25 search surface, not equality lookup.
    Text,
    /// Server-layer medulla-tsdb time-series index (CONCEPT:MEDULLA-KG.storage.incremental-temporal).
    /// Content-derived; served through its own range/PromQL surface.
    Temporal,
    /// Server-layer medulla-rdf derived-OWL materialized-closure index
    /// (CONCEPT:MEDULLA-KG.storage.incremental-derived-owl). Differentially materialized by the
    /// reasoner on-demand; its `apply_delta` is a documented no-op (see the adapter).
    DerivedOwl,
    /// Server-layer medulla-geo maintained spatial index (CONCEPT:MEDULLA-KG.storage.incremental-spatial, L37):
    /// a per-layer item set (`node_id -> bbox`) maintained incrementally by the committed
    /// write batch, backing a lazily-(re)built packed Hilbert R-tree — the persistent
    /// counterpart to `Op::SpatialScan`'s prior per-query ephemeral R-tree rebuild.
    /// Content-derived; served through its own bbox-query surface, not equality lookup.
    Spatial,
    /// A user-managed edge-native vector/text index (EH-351/EH-352): maintained
    /// from committed edge deltas, served through its own search surface.
    EdgeSearch,
    // Future index kinds register here (CONCEPT:AU-KG.query.text-spatial-time text / spatial / time)
    // with their own `SecondaryIndex` impl — the manager core does not change.
}

/// A structural predicate a planner can ask the manager to resolve. Equality-only
/// for now — the shape the label and property pushdowns already speak. A future
/// index kind that answers a different shape (a text MATCH, a spatial WITHIN, a
/// time BETWEEN) adds its own variant here.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Predicate {
    /// `n` carries label `0` across any of `type`/`node_type`/`label`/`labels`
    /// (mirrors `GraphCore::get_nodes_by_label`).
    LabelEq(String),
    /// Property `key` equals the canonical string `value` (mirrors
    /// `GraphCore::nodes_by_property`).
    PropertyEq { key: String, value: String },
}

/// Discoverability metadata for one registered index: enough for a planner to ask
/// "what covers column X / this predicate shape?" WITHOUT running a lookup. Cheap
/// to clone and free of any graph state.
#[derive(Debug, Clone)]
pub struct IndexDescriptor {
    pub kind: IndexKind,
    /// Columns this index covers. `["__label__"]` for the label index (a virtual
    /// column over the label fields); the demanded/seedable property keys for the
    /// property index (`None` ⇒ "any scalar column, demand-driven under the bound").
    pub columns: IndexColumns,
    /// Does this index serve a `Predicate`-shaped equality `lookup`? `false` for
    /// the discoverable-only vector / ontology indexes (kNN / lexical surfaces).
    pub serves_lookup: bool,
}

impl IndexDescriptor {
    /// Register an index served by its own search API, outside predicate
    /// equality lookup and column coverage.
    pub fn discoverable_only(kind: IndexKind) -> Self {
        Self {
            kind,
            columns: IndexColumns::NonColumnar,
            serves_lookup: false,
        }
    }
}

/// What columns an index covers, for discovery.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum IndexColumns {
    /// A fixed set of column names (e.g. the label virtual column).
    Fixed(Vec<String>),
    /// Any scalar column, indexed on demand under the bounded cap (the property
    /// index). A planner treats this as "covers any equality column".
    AnyScalarDemandDriven,
    /// Not a column-oriented index (vector kNN / ontology lexical) — discoverable
    /// by kind, not by column.
    NonColumnar,
}

/// The virtual column name the label index covers (label lives across several
/// physical fields, so it is exposed under one stable name to a planner).
pub const LABEL_COLUMN: &str = "__label__";

/// One secondary index behind the manager. Implementers keep their own cache
/// (lazy-built, `version()`/`mark_dirty`-invalidated) — the manager only routes.
/// `'static` (every impl in this codebase already is — owned server-lifetime
/// state, never a borrowed index) so [`Self::as_any`] can downcast a trait object
/// back to its concrete type (CONCEPT:MEDULLA-KG.query.served-text-index-binding — the planner
/// pushdown seam uses this to recover the server's concrete `GraphTextIndex`/
/// vector index from behind the generic registry instead of rebuilding a
/// throwaway snapshot index per query).
pub trait SecondaryIndex: Send + Sync + 'static {
    /// This index's kind, read from the descriptor so discovery and routing
    /// cannot disagree when an implementation has no special kind logic.
    fn kind(&self) -> IndexKind {
        self.descriptor().kind
    }

    /// Discoverability metadata — what this index covers, for a planner.
    fn descriptor(&self) -> IndexDescriptor;

    /// Does this index cover `predicate` (could resolve it via `lookup`)? Cheap,
    /// state-free — a planner calls this before committing to a `lookup`. An index
    /// with `serves_lookup == false` always returns `false`.
    fn covers(&self, _predicate: &Predicate) -> bool {
        false
    }

    /// Resolve `predicate` to the matching node ids via this index's cache,
    /// building/extending it lazily over `core`. Returns:
    ///   * `Some(ids)` — resolved through the index (possibly empty).
    ///   * `None` — this index can NOT resolve `predicate` under its policy (e.g.
    ///     the bounded property cap is full for a new key) ⇒ the caller full-scans.
    fn lookup(&self, _core: &GraphCore, _predicate: &Predicate) -> Option<Vec<String>> {
        None
    }

    /// Does this index derive its state from node CONTENT — the property blob of an
    /// added/updated node — rather than from ids/removals alone
    /// (CONCEPT:MEDULLA-KG.storage.incremental-text / .incremental-temporal)? A text or
    /// temporal index reads a node's fields, so it needs the coalescer to CAPTURE the
    /// property msgpack into each [`NodeChange`]; the vector/label/property/ontology
    /// indexes key off ids/removals only and keep the write hot path zero-clone.
    ///
    /// The DEFAULT is `false`. When a graph has NO content-consuming index registered,
    /// the coalescer skips the per-op blob clone entirely (the vector-only default
    /// path is unchanged); it captures blobs ONLY once such an index is registered.
    fn needs_content(&self) -> bool {
        false
    }

    /// Current build/completeness manifest.  Core-owned lazy descriptors do not
    /// persist a separate maintained store and therefore use the conservative
    /// default. Server-maintained indexes override both this and
    /// [`Self::publish_manifest`].
    fn manifest(&self) -> IndexManifest {
        IndexManifest::default()
    }

    /// Publish a lifecycle transition for a maintained index.  The registry calls
    /// this before/after recovery rebuilds; the write path advances it after a
    /// successful delta.  Default is a no-op for core-owned descriptors.
    fn publish_manifest(&self, _manifest: IndexManifest) {}

    /// Whether this implementation owns and enforces a persisted completeness
    /// manifest. Lightweight/custom indexes written before manifests existed keep
    /// the default `false`; server-maintained planner indexes override it.
    fn maintains_manifest(&self) -> bool {
        false
    }

    // ── Write-path maintenance seam (CONCEPT:MEDULLA-KG.storage.index-manager-seam) ─────────────
    //
    // These give the ONE registry a write side to match its read side. Every
    // registered index has one current incremental behavior. A failure marks the
    // maintained index stale; recovery rebuild is explicit and never runs as a
    // hidden write-path fallback.

    /// Incrementally apply a committed batch's `change` to this index's state.
    ///
    /// Core-owned lazy descriptors return `Ok(())` because their exact field-aware
    /// invalidation is performed once by `GraphCore` after this registry pass.
    /// Stateful indexes update their resident structures directly.
    fn apply_delta(&self, core: &GraphCore, change: &ChangeSet) -> Result<(), IndexError>;

    /// Write the entries of `change`, which names its preparation, where no reader finds them, as
    /// far as this index can. [`Self::apply_delta`] of the same preparation then only shows them.
    /// An index that prepares nothing does its whole work there (MEDULLA-TYPED-PACKS-R106.36).
    fn prepare_delta(&self, _change: &ChangeSet) {}

    /// The change of `prepared` is durable, or it is not and never will be. A prepared index keeps
    /// its entries for [`Self::apply_delta`], or throws them away.
    fn settle_prepared(&self, _prepared: PreparedDelta, _durable: bool) {}

    /// Write the entries that an index holds back for its next reader. The engine asks for it now
    /// and then, so nothing waits forever for a reader.
    fn write_waiting(&self) {}

    /// Rebuild — or, for a lazy index, invalidate for rebuild-on-read — this index
    /// over `core`. The manager's fallback when `apply_delta` can't maintain a delta.
    ///
    /// The DEFAULT is a no-op: the lazy label/property/path caches are invalidated
    /// centrally by [`GraphCore::invalidate_indexes`], so their descriptors need do
    /// nothing here. A stateful index that owns its own cache clears/rebuilds it.
    fn full_rebuild(&self, core: &GraphCore) -> Result<(), IndexError> {
        let _ = core;
        Ok(())
    }

    /// Downcast hook (CONCEPT:MEDULLA-KG.query.served-text-index-binding): recover the CONCRETE type behind this
    /// trait object. A REQUIRED method (not a default) — the `&Self -> &dyn Any`
    /// unsizing coercion needs `Self: Sized` at the impl site, which a default
    /// body typechecked generically over the trait's abstract `Self` cannot
    /// assume (that would exclude the method from the vtable, making it
    /// uncallable through `&dyn SecondaryIndex` — exactly the shape a caller
    /// needs). Every impl's body is the same one-liner: `fn as_any(&self) -> &dyn
    /// std::any::Any { self }`. A caller holding `&dyn SecondaryIndex` (e.g. via
    /// [`IndexManager::with_server_index`]) calls
    /// `.as_any().downcast_ref::<ConcreteType>()` to recover it — the seam a
    /// planner pushdown uses to reach the server-layer `GraphTextIndex` (or a
    /// future spatial/vector server index) directly, instead of rebuilding an
    /// equivalent index from a snapshot on every query.
    fn as_any(&self) -> &dyn std::any::Any;

    /// The user-managed lifecycle status of this index, when a user created it
    /// (EH-352). `None` for every built-in index.
    fn managed_status(&self) -> Option<ManagedIndexStatus> {
        None
    }

    /// Fence this index out of service before it is dropped: a build in flight
    /// must never activate afterwards. A no-op for built-in indexes.
    fn retire(&self) {}
}

/// The label index descriptor (CONCEPT:MEDULLA-KG.compute.consult-lazy). Holds no state — it routes to
/// `GraphCore::get_nodes_by_label`, which owns the lazy `label_index` cache.
#[derive(Debug, Default)]
pub struct LabelIndex;

impl SecondaryIndex for LabelIndex {
    fn kind(&self) -> IndexKind {
        IndexKind::Label
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn descriptor(&self) -> IndexDescriptor {
        IndexDescriptor {
            kind: IndexKind::Label,
            columns: IndexColumns::Fixed(vec![LABEL_COLUMN.to_string()]),
            serves_lookup: true,
        }
    }

    fn covers(&self, predicate: &Predicate) -> bool {
        matches!(predicate, Predicate::LabelEq(_))
    }

    fn lookup(&self, core: &GraphCore, predicate: &Predicate) -> Option<Vec<String>> {
        let Predicate::LabelEq(label) = predicate else {
            return None;
        };
        // Route to the existing lazy label index (un-capped id list). The label
        // index never refuses (always `Some`), so the planner always gets the set.
        let ids = core
            .get_nodes_by_label(label, 0)
            .into_iter()
            .map(|(id, _props)| id)
            .collect();
        Some(ids)
    }

    fn apply_delta(&self, _core: &GraphCore, _change: &ChangeSet) -> Result<(), IndexError> {
        Ok(())
    }
}

/// The property equality index descriptor (CONCEPT:MEDULLA-KG.query.concept-12). Holds no state — it
/// routes to `GraphCore::nodes_by_property`, which owns the bounded, demand-driven
/// `property_index` cache (incl. the cap + env seed policy).
#[derive(Debug, Default)]
pub struct PropertyEqIndex;

impl SecondaryIndex for PropertyEqIndex {
    fn kind(&self) -> IndexKind {
        IndexKind::Property
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn descriptor(&self) -> IndexDescriptor {
        IndexDescriptor {
            kind: IndexKind::Property,
            columns: IndexColumns::AnyScalarDemandDriven,
            serves_lookup: true,
        }
    }

    fn covers(&self, predicate: &Predicate) -> bool {
        matches!(predicate, Predicate::PropertyEq { .. })
    }

    fn lookup(&self, core: &GraphCore, predicate: &Predicate) -> Option<Vec<String>> {
        let Predicate::PropertyEq { key, value } = predicate else {
            return None;
        };
        // Route to the existing bounded property index. `None` here means the key
        // is not (and cannot be) indexed under the cap — the caller full-scans.
        core.nodes_by_property(key, value)
    }

    fn apply_delta(&self, _core: &GraphCore, _change: &ChangeSet) -> Result<(), IndexError> {
        Ok(())
    }
}

/// Discoverable-only descriptor for the aho-corasick ontology term index
/// (CONCEPT:MEDULLA-ORCH.routing.lexical-capability-escalation). It is NOT a `Predicate`-equality index — it serves a lexical
/// scan via `GraphCore::match_ontology_terms` — so it `covers` nothing and never
/// `lookup`s; it exists in the registry purely so a planner can enumerate it.
#[derive(Debug, Default)]
pub struct OntologyIndexDescriptor;

impl SecondaryIndex for OntologyIndexDescriptor {
    fn kind(&self) -> IndexKind {
        IndexKind::Ontology
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn descriptor(&self) -> IndexDescriptor {
        IndexDescriptor::discoverable_only(IndexKind::Ontology)
    }

    fn apply_delta(&self, _core: &GraphCore, _change: &ChangeSet) -> Result<(), IndexError> {
        Ok(())
    }
}

/// Discoverable-only descriptor for the vector index (the `SemanticStore`: HNSW or,
/// under the `ann` feature, medulla-ann IVF-PQ). It serves kNN via the semantic store's
/// own surface, not `Predicate` equality — so, like the ontology index, it `covers`
/// nothing and never `lookup`s; it is registered so a planner can ask "is there a
/// vector index?" through the one registry.
#[derive(Debug, Default)]
pub struct VectorIndexDescriptor;

impl SecondaryIndex for VectorIndexDescriptor {
    fn kind(&self) -> IndexKind {
        IndexKind::Vector
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn descriptor(&self) -> IndexDescriptor {
        IndexDescriptor::discoverable_only(IndexKind::Vector)
    }

    /// Incremental vector-store maintenance for a committed batch
    /// (CONCEPT:MEDULLA-KG.storage.incremental-ann). A REMOVED node's embedding must be
    /// tombstoned so kNN never returns a dead node — the `SemanticStore`
    /// (the native `medulla-ann` backend) already inserts/overwrites
    /// incrementally via `add_embedding`, and now removes incrementally via
    /// `remove_embedding` (arena swap-remove + index tombstone, no full rebuild).
    ///
    /// Embedding ADDS/UPDATES do NOT flow through the topology write batch — they
    /// arrive on the separate `TxnAddEmbedding` op (already incremental) — so this
    /// delta actions removals only. Runs under the coalescer's topology lock, so a
    /// concurrent hybrid read sees topology + embedding removal atomically.
    fn apply_delta(&self, core: &GraphCore, change: &ChangeSet) -> Result<(), IndexError> {
        if change.removed_nodes.is_empty() {
            return Ok(());
        }
        let mut store = core.semantic_store.write();
        for id in &change.removed_nodes {
            store.remove_embedding(id);
        }
        Ok(())
    }

    /// Explicit recovery compaction for the vector store. A clean compaction drops
    /// tombstones so the resident index reflects exactly the live embedding set.
    fn full_rebuild(&self, core: &GraphCore) -> Result<(), IndexError> {
        let store = core.semantic_store.read();
        store.force_compact();
        // MEDULLA-FEDERATED-QUERY-R040.5.6: an index that owns an identity is also compacted
        // to its low-storage artifact, from the manifest the index persisted.
        store
            .compact_low_storage_if_identified()
            .map_err(IndexError::Failed)?;
        Ok(())
    }
}

/// Builds the SERVER-LAYER secondary indexes for one graph (CONCEPT:MEDULLA-KG.storage.incremental-text /
/// .incremental-temporal / .incremental-derived-owl). The text (`medulla-text` Tantivy),
/// temporal (`medulla-tsdb`), and derived-OWL (`medulla-rdf` reasoner) indexes live ABOVE
/// `medulla-core` in the crate DAG, so `medulla-core` cannot name their concrete types — but
/// they implement [`SecondaryIndex`] (defined here), so the server layer hands them
/// in as boxed trait objects.
///
/// Mirrors [`medulla_graph_durable_tier::read_through::ReadThroughFactory`]: the [`crate::registry::GraphRegistry`]
/// calls [`for_graph`](Self::for_graph) once per graph — for every graph that already
/// exists when the factory is installed at startup, and for every graph created
/// afterward — and registers the returned indexes into that graph's `IndexManager`
/// via [`GraphCore::register_index`]. The committed-batch write path
/// ([`GraphCore::maintain_indexes`]) then drives their incremental
/// [`SecondaryIndex::apply_delta`] with no further per-write wiring.
pub trait SecondaryIndexFactory: Send + Sync {
    /// The server-layer secondary indexes for graph `name` (may be empty).
    fn for_graph(&self, name: &str) -> Vec<Box<dyn SecondaryIndex>>;
}

/// The single registry/seam over a graph's secondary indexes (CONCEPT:MEDULLA-KG.storage.index-manager-seam).
///
/// Owned by [`GraphCore`]. A planner consults ONE manager instead of bespoke
/// per-index checks:
///   * [`IndexManager::index_for`] — "which index covers this predicate?" (the
///     pushdown registry: medulla-query / medulla-plan ask this instead of hard-coding the
///     label/property checks).
///   * [`IndexManager::lookup`] — resolve a predicate through the covering index
///     (or `None` to full-scan).
///   * [`IndexManager::descriptors`] / [`IndexManager::descriptors_for_column`] —
///     "what indexes exist / cover column X?" (discovery, incl. the vector +
///     ontology indexes).
///
/// Invalidation stays where it always was: each concrete index's cache lives on
/// `GraphCore` and is dropped by `mark_dirty()`; the manager does not duplicate
/// that (`invalidate_all` is a hook the future stateful indexes can use).
///
/// **Two tiers of registered index.** The `indexes` vec is the FIXED set of
/// core-owned descriptors (label / property / ontology / vector), built once at
/// construction and read lock-free on the query hot path
/// (`index_for`/`lookup`/`descriptors`). The `server_indexes` vec holds the
/// SERVER-LAYER indexes (text / temporal / derived-OWL, CONCEPT:MEDULLA-KG.storage.incremental-text
/// etc.) registered AFTER construction by the [`SecondaryIndexFactory`] — they need
/// interior mutability (a graph gains them when the factory is installed), so they
/// sit behind an `RwLock`. They serve no `Predicate` lookup, so they never touch the
/// read hot path; only the write-batch maintenance loop ([`commit_batch`](Self::commit_batch)
/// / [`rebuild_all`](Self::rebuild_all)) iterates them.
pub struct IndexManager {
    indexes: Vec<Box<dyn SecondaryIndex>>,
    /// Server-layer indexes registered post-construction (text/temporal/derived-OWL).
    server_indexes: RwLock<Vec<Box<dyn SecondaryIndex>>>,
    /// Cached "some registered server index derives from node content" — read on the
    /// write hot path to decide whether the coalescer must capture property blobs.
    /// Set when a `needs_content` index registers; a single relaxed atomic load, no
    /// lock, keeps the vector-only default path zero-clone.
    content_capture: AtomicBool,
    /// One reader at a time brings a lagging index up to its rows.
    healing: parking_lot::Mutex<()>,
    /// A thread builds the incomplete server indexes again.
    rebuilding: AtomicBool,
}

impl std::fmt::Debug for IndexManager {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let mut kinds: Vec<IndexKind> = self.indexes.iter().map(|i| i.kind()).collect();
        kinds.extend(self.server_indexes.read().iter().map(|i| i.kind()));
        f.debug_struct("IndexManager")
            .field("kinds", &kinds)
            .field(
                "content_capture",
                &self.content_capture.load(Ordering::Relaxed),
            )
            .finish()
    }
}

impl Default for IndexManager {
    fn default() -> Self {
        Self::with_default_indexes()
    }
}

impl IndexManager {
    /// An empty manager (no indexes registered). Mostly for tests; production uses
    /// [`Self::with_default_indexes`].
    pub fn new() -> Self {
        Self {
            indexes: Vec::new(),
            server_indexes: RwLock::new(Vec::new()),
            content_capture: AtomicBool::new(false),
            healing: parking_lot::Mutex::new(()),
            rebuilding: AtomicBool::new(false),
        }
    }

    /// The default registry every `GraphCore` gets: the equality-serving LABEL and
    /// PROPERTY indexes, plus the discoverable-only ONTOLOGY and VECTOR indexes.
    /// A new index type is added by registering it here (extension point) — the
    /// rest of the manager is generic over the registry.
    pub fn with_default_indexes() -> Self {
        let mut mgr = Self::new();
        mgr.register(Box::new(LabelIndex));
        mgr.register(Box::new(PropertyEqIndex));
        mgr.register(Box::new(OntologyIndexDescriptor));
        mgr.register(Box::new(VectorIndexDescriptor));
        mgr
    }

    /// Register a CORE secondary index (label/property/ontology/vector).
    /// Construction-time only — the core set is fixed for a graph's lifetime and is
    /// read lock-free on the query hot path.
    pub fn register(&mut self, index: Box<dyn SecondaryIndex>) {
        self.indexes.push(index);
    }

    /// Register a SERVER-LAYER secondary index (text/temporal/derived-OWL,
    /// CONCEPT:MEDULLA-KG.storage.incremental-text etc.) AFTER construction, via `&self`
    /// (the [`SecondaryIndexFactory`] installs these when a graph is created, and
    /// `GraphCore` is shared behind an `Arc`). If the index derives from node content
    /// ([`SecondaryIndex::needs_content`]) this flips the cached `content_capture`
    /// flag so the write coalescer starts capturing property blobs for this graph.
    pub fn register_server_index(&self, index: Box<dyn SecondaryIndex>) {
        if index.needs_content() {
            self.content_capture.store(true, Ordering::Relaxed);
        }
        self.server_indexes.write().push(index);
    }

    /// Does any registered server index derive from node content, so the coalescer
    /// must capture the property blob into each [`NodeChange`]? A single relaxed
    /// atomic load on the write hot path — `false` (the default, no content index
    /// registered) keeps the vector-only path zero-clone.
    #[inline]
    pub fn wants_change_content(&self) -> bool {
        self.content_capture.load(Ordering::Relaxed)
    }

    /// Look up a registered SERVER-LAYER index (text/temporal/derived-OWL,
    /// CONCEPT:MEDULLA-KG.query.served-text-index-binding) by `kind` and run `f` against it WHILE holding the
    /// read lock, returning `f`'s result. This is the planner-pushdown seam: a
    /// caller ABOVE `medulla-core` (which cannot name the concrete server-side index
    /// types — they live above it in the crate DAG) recovers one via
    /// `idx.as_any().downcast_ref::<ConcreteType>()` inside `f`, searches/reads it
    /// directly, and returns an OWNED result — so no reference to the index (or
    /// the lock guard) ever escapes this call, keeping the seam lifetime-simple.
    /// `None` when no server-layer index of `kind` is registered on this graph
    /// (the caller falls back to its own snapshot-derived equivalent).
    pub fn with_server_index<F, R>(&self, kind: IndexKind, f: F) -> Option<R>
    where
        F: FnOnce(&dyn SecondaryIndex) -> R,
    {
        self.server_indexes
            .read()
            .iter()
            .find(|idx| idx.kind() == kind)
            .map(|idx| f(idx.as_ref()))
    }

    /// The pushdown registry's core question: the first registered index that
    /// covers `predicate`, or `None` if no index does (the caller full-scans). One
    /// seam — medulla-query's `supports_filters_pushdown` and medulla-plan's Filter leg ask
    /// THIS instead of hard-coding the label/property checks.
    pub fn index_for(&self, predicate: &Predicate) -> Option<&dyn SecondaryIndex> {
        self.indexes
            .iter()
            .map(|b| b.as_ref())
            .find(|idx| idx.covers(predicate))
    }

    /// Resolve `predicate` through its covering index, building the index's cache
    /// lazily over `core`. `None` ⇒ no covering index, OR the covering index
    /// refused under its policy (bounded cap) ⇒ the caller full-scans.
    pub fn lookup(&self, core: &GraphCore, predicate: &Predicate) -> Option<Vec<String>> {
        self.index_for(predicate)?.lookup(core, predicate)
    }

    /// Descriptors for every registered index — discovery for a planner ("what
    /// indexes exist?"), including the discoverable-only vector + ontology indexes.
    pub fn descriptors(&self) -> Vec<IndexDescriptor> {
        self.indexes.iter().map(|i| i.descriptor()).collect()
    }

    /// Descriptors of every index that covers `column` — "what indexes cover
    /// column X?". A `Fixed`-column index matches by name; an
    /// `AnyScalarDemandDriven` index (the property index) matches ANY column (it
    /// indexes on demand under the bound); a `NonColumnar` index never matches a
    /// column query.
    pub fn descriptors_for_column(&self, column: &str) -> Vec<IndexDescriptor> {
        self.descriptors()
            .into_iter()
            .filter(|d| match &d.columns {
                IndexColumns::Fixed(cols) => cols.iter().any(|c| c == column),
                IndexColumns::AnyScalarDemandDriven => true,
                IndexColumns::NonColumnar => false,
            })
            .collect()
    }

    /// Invalidate every registered index over `core`. The label/property indexes
    /// are invalidated by `GraphCore::mark_dirty()` (their cache lives there), so
    /// this is currently a no-op for them; it is the hook a FUTURE index whose
    /// cache lives in its own struct uses to clear on a write. Kept so the
    /// invalidation seam is single even as index types are added.
    pub fn invalidate_all(&self, core: &GraphCore) {
        let _ = core;
        // No registered index holds its own cache yet; future stateful indexes
        // clear theirs here. The label/property caches are cleared by mark_dirty.
    }

    /// Maintain every registered index for a committed write batch
    /// (CONCEPT:MEDULLA-KG.storage.write-changeset) through
    /// [`SecondaryIndex::apply_delta`]. Called by [`GraphCore::maintain_indexes`]
    /// inside the coalescer's topology lock so topology + index moves publish
    /// together. Returns a [`BatchMaintenance`] tally (deltas applied vs rebuilt).
    ///
    /// This convenience form is for callers that do not hold the topology lock.
    /// Lock-owning mutation paths use [`Self::commit_batch_at`] and supply their
    /// already-observed counts, avoiding a recursive graph-lock acquisition.
    pub fn commit_batch(&self, core: &GraphCore, change: &ChangeSet) -> BatchMaintenance {
        self.commit_batch_at(
            core,
            change,
            core.version().saturating_add(change.len() as u64),
            core.node_count() as u64,
            core.edge_count() as u64,
        )
    }

    /// Maintain indexes and publish an explicit target-version/completeness tuple.
    /// Compound operations such as public `BatchUpdate` advance the graph version
    /// once even when they contain many row mutations, while the write coalescer
    /// advances it once per independently acknowledged write.
    pub fn commit_batch_at(
        &self,
        core: &GraphCore,
        change: &ChangeSet,
        target_version: u64,
        node_count: u64,
        edge_count: u64,
    ) -> BatchMaintenance {
        let mut tally = BatchMaintenance::default();
        if !change.is_empty() {
            for idx in &self.indexes {
                match idx.apply_delta(core, change) {
                    Ok(()) => tally.deltas_applied += 1,
                    Err(_) => tally.failures += 1,
                }
            }
        }
        // Server-layer indexes (text/temporal/derived-OWL) — driven by the SAME batch
        // delta so text/tsdb/reason stay in step with the topology under one lock
        // (CONCEPT:MEDULLA-KG.storage.incremental-text / .incremental-temporal / .incremental-derived-owl).
        // Their `apply_delta` reads ONLY the ChangeSet's captured blobs — NEVER
        // `core`'s topology lock, which this batch already holds. A failure marks
        // the manifest stale and excludes the index from planner selection.
        let target = IndexManifest::valid(target_version, node_count, edge_count);
        for idx in self.server_indexes.read().iter() {
            let step = maintain_server_index(idx.as_ref(), core, change, target);
            record_server_index_step(&mut tally, step);
        }
        tally
    }

    /// Let every server index prepare `change` (see [`SecondaryIndex::prepare_delta`]).
    pub fn prepare_server_indexes(&self, change: &ChangeSet) {
        for idx in self.server_indexes.read().iter() {
            idx.prepare_delta(change);
        }
    }

    /// Tell every server index what became of `prepared` (see
    /// [`SecondaryIndex::settle_prepared`]).
    pub fn settle_prepared(&self, prepared: PreparedDelta, durable: bool) {
        for idx in self.server_indexes.read().iter() {
            idx.settle_prepared(prepared, durable);
        }
    }

    /// Let every server index write what it holds back (see [`SecondaryIndex::write_waiting`]).
    pub fn write_waiting(&self) {
        for idx in self.server_indexes.read().iter() {
            idx.write_waiting();
        }
    }

    /// Rebuild every server-maintained index against one stable source snapshot,
    /// publishing `Valid` only after the build succeeds.  Failure remains
    /// explicit and planner-ineligible.
    pub fn rebuild_server_indexes(&self, core: &GraphCore) {
        self.rebuild_server_indexes_where(core, |_| true);
    }

    /// [`Self::rebuild_server_indexes`] for the indexes whose manifest is `wanted`.
    fn rebuild_server_indexes_where(
        &self,
        core: &GraphCore,
        wanted: impl Fn(&IndexManifest) -> bool,
    ) {
        let source_snapshot_version = core.version();
        let nodes = core.node_count() as u64;
        let edges = core.edge_count() as u64;
        for idx in self.server_indexes.read().iter() {
            if !wanted(&idx.manifest()) {
                continue;
            }
            idx.publish_manifest(IndexManifest::building(
                source_snapshot_version,
                IndexCompletenessCursor {
                    nodes: 0,
                    edges: 0,
                    complete: false,
                },
            ));
            match idx.full_rebuild(core) {
                Ok(()) => idx.publish_manifest(IndexManifest::valid(
                    source_snapshot_version,
                    nodes,
                    edges,
                )),
                Err(_) => {
                    idx.publish_manifest(idx.manifest().marked_incomplete(IndexValidity::Failed));
                }
            }
        }
    }

    /// Snapshot of every server index manifest for health/readiness reporting.
    pub fn server_manifests(&self) -> Vec<(IndexKind, IndexManifest)> {
        self.server_indexes
            .read()
            .iter()
            .map(|index| (index.kind(), index.manifest()))
            .collect()
    }
}
