//! The rows of a graph with all that is derived from them, as one image
//! (MEDULLA-DURABLE-KERNEL-R064.10).
//!
//! An ordinary write changes the image a graph shows. A commit that brings a whole image fills a
//! new one beside it, and the graph shows that one in a single step: a reader has the old rows or
//! the new ones and never a part of either. Every method of [`GraphCore`] that reads takes its
//! image once. A request that only reads has the image it began with to its end
//! ([`medulla_semantic_index::unreadable::kept_image`]).

use std::ops::Deref;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use arc_swap::{ArcSwap, Guard};
use medulla_semantic_index::semantic::SemanticStore;
use parking_lot::{ArcRwLockReadGuard, ArcRwLockWriteGuard, RawRwLock};

use super::*;

/// The rows of one graph and what was built from them. Each part keeps the lock it always had.
#[derive(Debug)]
pub struct Image {
    /// The write version of the graph (see [`GraphCore::version`]). An image that was replaced
    /// keeps its last one.
    pub(super) version: AtomicU64,
    /// Whether the graph shows another image by now.
    pub(super) closed: AtomicBool,
    pub(super) topo: Arc<RwLock<Topology>>,
    /// The content of the nodes by their ids.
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
    pub(super) semantic_store: Arc<RwLock<SemanticStore>>,
    /// Authoritative keyed shapes and ontology sources for this graph. The
    /// immutable core catalog and graph-local dynamic set are one snapshot value,
    /// so rollback, recovery and Raft installation cannot mix schema versions.
    pub(super) schema_sources: RwLock<Arc<GraphSchemaSources>>,
    /// Cached aho-corasick index of capability-node terms for the lexical
    /// classification gate (CONCEPT:MEDULLA-ORCH.routing.lexical-capability-escalation). Built lazily and reused while the
    /// node count is unchanged, so `match_ontology_terms` is ~µs per query
    /// instead of a full node scan. `None` until first use / after invalidation.
    pub(super) ontology_index: RwLock<Option<OntologyTermIndex>>,
    /// Cached secondary label index (CONCEPT:MEDULLA-KG.compute.consult-lazy): `label → node ids` so
    /// `get_nodes_by_label` is an O(1) map lookup instead of a full DashMap scan
    /// that deserializes every node's properties. Built lazily on first label
    /// lookup and invalidated when a successful node write can affect labels — a property update can change a
    /// node's label without changing `node_count`, so this index must NOT key its
    /// validity on node count the way the ontology index does. `None` until first
    /// use / after invalidation. A node appears under every label it carries
    /// across `type`/`node_type`/`label`/`labels` (mirrors `get_nodes_by_label`).
    pub(super) label_index: RwLock<Option<HashMap<String, Vec<String>>>>,
    /// Sorted node ids for the unlabeled keyset scan. Without this derived cache,
    /// every `MATCH (n) ... LIMIT k` page copied and sorted all N ids before
    /// returning k rows. It is built lazily from topology and invalidated with the
    /// other node-derived caches after a committed write, making warm pages
    /// O(log N + k) instead of O(N log N). Property bytes are never retained here.
    pub(super) node_id_index: RwLock<Option<Vec<String>>>,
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
    pub(super) edge_key_index: RwLock<Option<Vec<(String, String)>>>,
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
    pub(super) property_index: RwLock<Option<PropertyIndex>>,
    /// Cached inverted JSONPath path-index (CONCEPT:MEDULLA-KG.compute.json-deep-indexing — document/JSON deep
    /// indexing): `jsonpath → value → ids` (equality/`->>`) + `jsonpath → ids`
    /// (existence/`@>` selectivity), so a deep JSON filter is index-accelerated
    /// instead of a full node scan. Bounded + demand-driven exactly like
    /// `property_index`, and invalidated when a node write can affect a covered path —
    /// a JSON write can change a nested value without changing `node_count`, so
    /// validity must NOT key on node count. `None` until first use / after
    /// invalidation.
    pub(super) path_index: RwLock<Option<PathIndex>>,
    /// Bloom-filter guard on the `read_through` NEGATIVE-lookup path
    /// (CONCEPT:MEDULLA-KG.storage.bloom-negative-lookup-guard): populated on every
    /// `AddNode` and on every full/complete node-set (re)materialization, so a
    /// RAM miss for a node id that was NEVER seen skips the blocking redb
    /// point-read entirely. `RwLock` because the filter is replaced wholesale
    /// (resized) on a full re-materialization (`replace_snapshot`); ordinary
    /// inserts only need the read guard (bit words are `AtomicU64`). See
    /// `medulla_graph_durable_tier::bloom`.
    pub(super) node_bloom: RwLock<medulla_graph_durable_tier::bloom::NodeBloomFilter>,
    /// Whether `node_bloom` currently reflects the COMPLETE known durable node-id
    /// set for this graph (as opposed to only the ids added so far in a
    /// paged-lazy-open still in progress — CONCEPT:MEDULLA-KG.sharding.paged-lazy-open).
    /// While `false`, `read_through_get` never consults the filter (falls
    /// through to the original always-read behavior), so a not-yet-paged-in
    /// node can never be mistaken for a genuine absence. Set by the registry on
    /// a full/eager load and on the final page of a paged-lazy open; also set by
    /// `replace_snapshot`, which always rebuilds the filter from a COMPLETE
    /// node set.
    pub(super) bloom_complete: std::sync::atomic::AtomicBool,
    /// Version stamps for the lazy node-derived indexes (CONCEPT:MEDULLA-KG.storage.incremental-index-stamp,
    /// W1.6/P7). Each records the graph `version()` through which its index's CONTENTS have been
    /// maintained (built or incrementally updated by `maintain_indexes`). `mark_dirty` drops an
    /// index only when its stamp is STALE relative to the write's new version — so a write whose
    /// maintenance step already brought the index current (an ADD/REMOVE incrementally applied to
    /// the postings, rather than a full rebuild) is PRESERVED, while a write that bypassed
    /// maintenance (leaving a stale stamp) still invalidates. Stamps are read + written under
    /// each index's own `RwLock`, so the stamp and its index contents move atomically.
    pub(super) index_stamps: IndexStamps,
    /// Dependency clock for the result cache's dependency-scoped invalidation
    /// (CONCEPT:MEDULLA-KG.coordination.dependency-scoped-cache-invalidation, W1.6/P7, feature `result-cache`).
    /// A write bumps only the label / key / node / edge dimensions it touched; a cached result
    /// survives every write disjoint from the query's dependency set. See `crate::dep_scope`.
    /// `Arc`-wrapped (not a bare value) so [`GraphCore::analysis_snapshot_versioned`] can hand a
    /// SHARED, live handle to it into a [`ProjectionScope`] riding along on a [`GraphView`] —
    /// the same continuously-fed clock instance, not a fork of its state — letting `medulla-query`'s
    /// GDS procedures (which see only `&GraphView`, never the lock-bearing `GraphCore`) validate
    /// a named graph projection against it (CONCEPT:MEDULLA-KG.query.named-graph-projection-catalog,
    /// W4.5/N5). Every existing accessor/call site is unaffected: `&DepClock` methods take
    /// `&self` (interior mutability throughout), so they resolve through the `Arc` via ordinary
    /// auto-deref with no call-site changes.
    #[cfg(feature = "result-cache")]
    pub(super) dep_clock: Arc<medulla_query_cache::dep_scope::DepClock>,
    /// Version-keyed query-RESULT cache (CONCEPT:MEDULLA-KG.coordination.distributed-cache-coherence, feature `result-cache`).
    /// Caches the serialized bytes of a read query (`Sql`/`Cypher`/`Sparql`/
    /// `UnifiedQuery`) keyed by `(query-hash, version())`. A repeated identical query
    /// on an UNCHANGED graph hits; any write bumps `version` so the next lookup keys
    /// on a new version and misses (recompute) — staleness is impossible by
    /// construction. Bounded LRU, pure-Rust, so it folds into the lean Pi tier.
    #[cfg(feature = "result-cache")]
    pub(super) result_cache: Arc<medulla_query_cache::result_cache::ResultCache>,
    /// Named graph-projection catalog (CONCEPT:MEDULLA-KG.query.named-graph-projection-catalog, W4.5 /
    /// N5, feature `result-cache`) — the `gds.graph.project`-equivalent: a materialized
    /// projection an algorithm re-runs against without re-scanning the graph, invalidated via
    /// [`GraphCore::dep_clock`] (reused, not duplicated). `Arc`-wrapped for the SAME reason as
    /// `dep_clock`: shared into a [`GraphView`]'s [`ProjectionScope`] so `medulla-query`'s `gds.*`
    /// procedures can populate/consult it. See `crate::projection_catalog`.
    #[cfg(feature = "result-cache")]
    pub(super) graph_projections: Arc<medulla_query_cache::projection_catalog::ProjectionCatalog>,
    /// D-OP-1 / D-OB-20 — bounded per-actor cache of `GraphReadAuthority::project_core`'s
    /// RLS projection, invalidated by `version` advancing. See
    /// `crate::rls_projection_cache` for the full rationale (mirrors the
    /// invalidate-on-version-change idiom `ontology_index`/`label_index` already use,
    /// extended to be per-actor). Only ever populated/consulted from the
    /// `security`-gated half of `project_core` (`src/server/access.rs`).
    #[cfg(feature = "security")]
    pub(super) rls_projection_cache: crate::rls_projection_cache::ProjectionCache,
    /// perf/cold-query-floor-analysis (UNCOMPILED proposal, not yet wired into any
    /// caller) — bounded per-actor cache of the RLS-FILTERED `GraphView`
    /// `Method::CypherQuery`'s cache-miss path would build, sibling of
    /// `rls_projection_cache` immediately above (same invalidate-on-version-change +
    /// whole-image `generation` idiom) but holding the lighter-weight `GraphView`
    /// instead of a second whole `GraphCore`. See `crate::rls_view_cache`.
    #[cfg(feature = "security")]
    pub(super) rls_view_cache: crate::rls_view_cache::FilteredViewCache,
    /// perf/row-visibility-index: cached `node_id -> RowVisibility` for every
    /// currently-live node, mirroring `label_index`'s exact shape and idiom
    /// (`RwLock<Option<HashMap<..>>>`, built lazily via [`GraphCore::live_visibility_index`]
    /// / [`GraphCore::build_visibility_index`], stamped via `index_stamps.visibility`,
    /// dropped by [`GraphCore::invalidate_indexes`] / [`GraphCore::invalidate_node_indexes_if_stale`]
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
    pub(super) visibility_index: RwLock<Option<HashMap<String, crate::rls::RowVisibility>>>,
    /// Ends the answers that were kept under rights somebody may have lost since.
    pub(super) rights_mark: Arc<super::rights_mark::RightsMark>,
}

impl Image {
    pub(super) fn empty() -> Self {
        Self {
            version: AtomicU64::new(0),
            closed: AtomicBool::new(false),
            topo: Arc::default(),
            node_properties: DashMap::new(),
            edge_properties: DashMap::new(),
            semantic_store: Arc::new(RwLock::new(SemanticStore::new())),
            schema_sources: RwLock::new(Arc::new(GraphSchemaSources::default())),
            ontology_index: RwLock::new(None),
            label_index: RwLock::new(None),
            node_id_index: RwLock::new(None),
            edge_key_index: RwLock::new(None),
            property_index: RwLock::new(None),
            path_index: RwLock::new(None),
            node_bloom: RwLock::new(medulla_graph_durable_tier::bloom::NodeBloomFilter::default()),
            bloom_complete: AtomicBool::new(false),
            index_stamps: IndexStamps::default(),
            #[cfg(feature = "result-cache")]
            dep_clock: Arc::new(medulla_query_cache::dep_scope::DepClock::new()),
            #[cfg(feature = "result-cache")]
            result_cache: Arc::new(medulla_query_cache::result_cache::ResultCache::new()),
            #[cfg(feature = "result-cache")]
            graph_projections: Arc::new(
                medulla_query_cache::projection_catalog::ProjectionCatalog::new(),
            ),
            #[cfg(feature = "security")]
            rls_projection_cache: crate::rls_projection_cache::ProjectionCache::default(),
            #[cfg(feature = "security")]
            rls_view_cache: crate::rls_view_cache::FilteredViewCache::default(),
            #[cfg(feature = "security")]
            visibility_index: RwLock::new(None),
            rights_mark: Arc::default(),
        }
    }

    /// Whether the graph shows another image by now.
    pub(super) fn is_closed(&self) -> bool {
        self.closed.load(Ordering::Acquire)
    }

    /// The write version of these rows.
    pub fn version(&self) -> u64 {
        self.version.load(Ordering::Acquire)
    }

    /// The schemas and ontologies these rows were written under.
    pub fn schema_sources(&self) -> Arc<GraphSchemaSources> {
        Arc::clone(&self.schema_sources.read())
    }

    /// Every node with its content.
    pub(super) fn nodes(&self) -> Vec<(String, Arc<Vec<u8>>)> {
        let rows = self.node_properties.iter();
        rows.map(|row| (row.key().clone(), row.value().clone()))
            .collect()
    }

    /// Every edge with its content.
    pub(super) fn edges(&self) -> Vec<(String, String, Arc<Vec<u8>>)> {
        let mut res = Vec::new();
        for entry in self.edge_properties.iter() {
            let (src, tgt) = entry.key();
            for props in entry.value() {
                res.push((src.clone(), tgt.clone(), props.clone()));
            }
        }
        res
    }

    /// Take the content of a row from `other` where it is the same, so two images that are there
    /// at the same time hold it once.
    pub(super) fn share_with(&self, other: &Self) {
        for mut row in self.node_properties.iter_mut() {
            if let Some(held) = other.node_properties.get(row.key()) {
                share(row.value_mut(), &held);
            }
        }
        for mut rows in self.edge_properties.iter_mut() {
            if let Some(held) = other.edge_properties.get(rows.key()) {
                for (row, held) in rows.value_mut().iter_mut().zip(held.iter()) {
                    share(row, held);
                }
            }
        }
    }
}

fn share(row: &mut Arc<Vec<u8>>, held: &Arc<Vec<u8>>) {
    if !Arc::ptr_eq(row, held) && *row == *held {
        *row = Arc::clone(held);
    }
}

/// The image one read or one write works on.
pub enum ImageRef {
    /// The one the graph shows.
    Shown(Guard<Arc<Image>>),
    /// The one the running request began with.
    Kept(Arc<Image>),
}

impl Deref for ImageRef {
    type Target = Image;

    fn deref(&self) -> &Image {
        match self {
            Self::Shown(image) => image,
            Self::Kept(image) => image,
        }
    }
}

/// The images of one graph.
#[derive(Debug)]
pub(super) struct Images {
    /// Tells the graph from every other one of this process.
    graph: u64,
    shown: ArcSwap<Image>,
    /// Whether another image was shown before this one.
    replaced: AtomicBool,
    /// Whether the graph is one of the engine's, and not the working copy of one request.
    served: AtomicBool,
    /// How many writes began, whether they made a version or not.
    writes: AtomicU64,
}

impl Images {
    pub(super) fn of(image: Image) -> Arc<Self> {
        static GRAPHS: AtomicU64 = AtomicU64::new(0);
        Arc::new(Self {
            graph: GRAPHS.fetch_add(1, Ordering::Relaxed),
            shown: ArcSwap::from_pointee(image),
            replaced: AtomicBool::new(false),
            served: AtomicBool::new(false),
            writes: AtomicU64::new(0),
        })
    }

    /// The image the graph shows, for a write.
    pub(super) fn live(&self) -> ImageRef {
        ImageRef::Shown(self.shown.load())
    }

    /// The image the running work reads.
    pub(super) fn read(&self) -> ImageRef {
        // In this order: who finds the new image finds what `show` did before it.
        let shown = self.shown.load();
        match self.kept() {
            Some(kept) => ImageRef::Kept(kept),
            None => ImageRef::Shown(shown),
        }
    }

    /// The older image the running request reads, when it has one.
    pub(super) fn kept(&self) -> Option<Arc<Image>> {
        if !self.replaced.load(Ordering::Acquire) {
            return None;
        }
        medulla_semantic_index::unreadable::kept_image(self.graph)?
            .downcast()
            .ok()
    }

    fn shows(&self, image: &Arc<Image>) -> bool {
        Arc::ptr_eq(image, &self.shown.load())
    }

    /// The image the graph shows, with its structure locked for one writer. No other image is
    /// shown while the lock is held.
    pub(super) fn write(&self) -> (Arc<Image>, TopologyWrite) {
        let locked = self.lock();
        self.writes.fetch_add(1, Ordering::AcqRel);
        locked
    }

    /// How many writes began here.
    pub(super) fn writes(&self) -> u64 {
        self.writes.load(Ordering::Acquire)
    }

    fn lock(&self) -> (Arc<Image>, TopologyWrite) {
        loop {
            let image = self.shown.load_full();
            let topology = image.topo.write_arc();
            if self.shows(&image) {
                return (image, topology);
            }
        }
    }

    /// As [`Self::write`], for a change of rows that leaves the structure alone.
    pub(super) fn write_rows(&self) -> (Arc<Image>, ArcRwLockReadGuard<RawRwLock, Topology>) {
        loop {
            let image = self.shown.load_full();
            let topology = image.topo.read_arc();
            if self.shows(&image) {
                return (image, topology);
            }
        }
    }

    /// Show `next`, made ready by `last` under the locks of the image shown so far. Each request
    /// that reads now keeps that one.
    /// False, and nothing is shown, when `last` says so.
    pub(super) fn show(
        &self,
        mut next: Image,
        last: impl FnOnce(&Image, &mut Image) -> bool,
    ) -> bool {
        let (image, topology) = self.lock();
        let vectors = image.semantic_store.write_arc();
        if !last(&image, &mut next) {
            return false;
        }
        image.closed.store(true, Ordering::Release);
        let next = Arc::new(next);
        if self.served.load(Ordering::Acquire) {
            self.replaced.store(true, Ordering::Release);
            let kept: Arc<dyn std::any::Any + Send + Sync> = Arc::clone(&image) as _;
            medulla_semantic_index::replace_image(self.graph, &kept, || self.shown.store(next));
        } else {
            self.shown.store(next);
        }
        drop((vectors, topology));
        true
    }

    /// Requests of others read this graph from now on.
    pub(super) fn serve(&self) {
        self.served.store(true, Ordering::Release);
    }

    /// The image shown, of a graph that nobody else holds.
    fn into_shown(self) -> Option<Image> {
        Arc::into_inner(self.shown.into_inner())
    }
}

/// The write lock on the structure of a graph.
pub type TopologyWrite = ArcRwLockWriteGuard<RawRwLock, Topology>;

/// The vectors of a graph: those of the image that is read, and to write those of the image the
/// graph shows.
#[derive(Debug, Clone)]
pub struct Vectors(pub(super) Arc<Images>);

impl Vectors {
    /// The store of the image the running work reads.
    pub fn store(&self) -> Arc<RwLock<SemanticStore>> {
        Arc::clone(&self.0.read().semantic_store)
    }

    /// Lock the store of the image the running work reads.
    pub fn read(&self) -> ArcRwLockReadGuard<RawRwLock, SemanticStore> {
        self.0.read().semantic_store.read_arc()
    }

    /// As [`Self::read`], and `None` when a writer holds it.
    pub fn try_read(&self) -> Option<ArcRwLockReadGuard<RawRwLock, SemanticStore>> {
        self.0.read().semantic_store.try_read_arc()
    }

    /// Lock the store of the image the graph shows for one writer. No other image is shown while
    /// the lock is held.
    pub fn write(&self) -> ArcRwLockWriteGuard<RawRwLock, SemanticStore> {
        loop {
            let image = self.0.shown.load_full();
            let vectors = image.semantic_store.write_arc();
            if self.0.shows(&image) {
                self.0.writes.fetch_add(1, Ordering::AcqRel);
                return vectors;
            }
        }
    }
}

impl GraphCore {
    /// The graph is one of the engine's from now on. A request that reads it keeps the image it
    /// began with, which a working copy that ends with its request does not need.
    pub fn serve(&self) {
        self.images.serve();
    }

    /// Hold the content of the nodes `nodes` and of the edges `edges` once with `other`, where it
    /// is the same there. For a graph that is loaded beside `other` to take its place.
    pub fn share_rows_with<'r>(
        &self,
        other: &Self,
        nodes: impl IntoIterator<Item = &'r str>,
        edges: impl IntoIterator<Item = (&'r str, &'r str)>,
    ) {
        let (image, other) = (self.live(), other.live());
        for id in nodes {
            if let Some(held) = other.node_properties.get(id) {
                if let Some(mut row) = image.node_properties.get_mut(id) {
                    share(row.value_mut(), &held);
                }
            }
        }
        for (source, target) in edges {
            let pair = (source.to_string(), target.to_string());
            if let Some(held) = other.edge_properties.get(&pair) {
                if let Some(mut rows) = image.edge_properties.get_mut(&pair) {
                    for (row, held) in rows.value_mut().iter_mut().zip(held.iter()) {
                        share(row, held);
                    }
                }
            }
        }
    }

    /// An empty working copy that names `version` as the one it is made from.
    pub fn copy_of_version(version: u64) -> Self {
        Self::with_image(Image {
            version: version.into(),
            ..Image::empty()
        })
    }

    /// The image of a graph that nobody else holds.
    pub(super) fn into_image(self) -> Image {
        let Self {
            images,
            semantic_store,
            ..
        } = self;
        drop(semantic_store);
        Arc::into_inner(images)
            .and_then(Images::into_shown)
            .expect("a graph that was moved here has no other holder")
    }

    /// The rows of the graph as the running work reads them. Whoever reads more than one row
    /// through it reads all of one image.
    pub fn image(&self) -> ImageRef {
        self.images.read()
    }

    /// The rows the graph shows, for a write that holds the graph against others.
    pub fn live(&self) -> ImageRef {
        self.images.live()
    }

    /// Whether the running request reads an image that the graph shows no more.
    pub fn is_superseded(&self) -> bool {
        self.images.kept().is_some()
    }
}
