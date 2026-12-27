use std::collections::HashMap;
use std::sync::{Arc, OnceLock};

use dashmap::DashMap;
use parking_lot::RwLock;
use petgraph::visit::EdgeRef;

#[cfg(feature = "result-cache")]
use super::view::ProjectionScope;
use super::{GraphCore, GraphView, Image, Topology};
use medulla_graph_schema_sources::{
    lift_v2_integrity_policy, GraphSchemaSources, LegacyIntegrityPolicy,
};

/// Owned, serializable graph state used for isolated mutation staging and portable
/// transfer (CONCEPT:MEDULLA-KG.storage.nonblocking-checkpoint). Two properties matter:
///
/// * **Short lock scope:** producing it clones node/edge/ledger/semantic data so
///   encoding and isolated execution happen after the topology lock is released.
/// * **Direct serialization (A3):** encoded straight via `rmp_serde`. Node/edge
///   properties are already MessagePack byte blobs, so the current snapshot schema
///   never detours through `serde_json::Value` or allocates a second property image.
/// * **Strict persisted schema:** the mandatory version and unknown-field rejection
///   prevent a partial or differently shaped image from being accepted as current.
pub const GRAPH_SNAPSHOT_SCHEMA_VERSION: u16 = 3;

/// KNOWN GAP (2026-08-12): does NOT carry `GraphCore::schema_refs` (the A18
/// TBox/ABox live reverse index) — see that field's own doc for the full
/// consequence (the mutation gateway's staged-commit pipeline silently drops
/// schema marks for gateway-routed native writes) and why fixing it is a
/// deliberately deferred, separately-scoped durable-schema migration.
#[derive(Clone, serde::Serialize)]
#[serde(deny_unknown_fields)]
pub struct GraphSnapshot {
    pub schema_version: u16,
    /// Required current-schema authority. Core entries are reconciled to the
    /// running binary as one atomic set when an older engine image is loaded.
    pub schema_sources: Arc<GraphSchemaSources>,
    // Arc-valued (Phase C-A): building a snapshot clones Arc pointers, not the
    // property bytes. The serialized current schema remains an owned byte array.
    pub nodes: Vec<(String, Arc<Vec<u8>>)>,
    pub edges: Vec<(String, String, Arc<Vec<u8>>)>,
    pub ledger: Vec<String>,
    pub semantic_store: medulla_semantic_index::semantic::SemanticStore,
}

#[derive(serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct GraphSnapshotCurrent {
    schema_version: u16,
    schema_sources: Arc<GraphSchemaSources>,
    nodes: Vec<(String, Arc<Vec<u8>>)>,
    edges: Vec<(String, String, Arc<Vec<u8>>)>,
    ledger: Vec<String>,
    semantic_store: medulla_semantic_index::semantic::SemanticStore,
}

/// Exact persisted v2 layout. This is deliberately private to decoding: new
/// snapshots can only encode the current keyed authority.
#[derive(serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct LegacyGraphSnapshot {
    schema_version: u16,
    integrity_policy: Option<LegacyIntegrityPolicy>,
    nodes: Vec<(String, Arc<Vec<u8>>)>,
    edges: Vec<(String, String, Arc<Vec<u8>>)>,
    ledger: Vec<String>,
    semantic_store: medulla_semantic_index::semantic::SemanticStore,
}

#[derive(serde::Deserialize)]
#[serde(untagged)]
enum GraphSnapshotWire {
    Current(GraphSnapshotCurrent),
    V2(LegacyGraphSnapshot),
}

impl<'de> serde::Deserialize<'de> for GraphSnapshot {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        use serde::de::Error as _;

        match GraphSnapshotWire::deserialize(deserializer)? {
            GraphSnapshotWire::Current(value) => {
                if value.schema_version != GRAPH_SNAPSHOT_SCHEMA_VERSION {
                    return Err(D::Error::custom(format!(
                        "unsupported graph snapshot schema version {}; expected {}",
                        value.schema_version, GRAPH_SNAPSHOT_SCHEMA_VERSION
                    )));
                }
                let schema_sources = Arc::new(
                    Arc::unwrap_or_clone(value.schema_sources)
                        .reconciled_current_core()
                        .map_err(D::Error::custom)?,
                );
                Ok(Self {
                    schema_version: value.schema_version,
                    schema_sources,
                    nodes: value.nodes,
                    edges: value.edges,
                    ledger: value.ledger,
                    semantic_store: value.semantic_store,
                })
            }
            GraphSnapshotWire::V2(value) => {
                if value.schema_version != 2 {
                    return Err(D::Error::custom(format!(
                        "unsupported legacy graph snapshot schema version {}",
                        value.schema_version
                    )));
                }
                Ok(Self {
                    schema_version: GRAPH_SNAPSHOT_SCHEMA_VERSION,
                    schema_sources: lift_v2_integrity_policy(value.integrity_policy)
                        .map_err(D::Error::custom)?,
                    nodes: value.nodes,
                    edges: value.edges,
                    ledger: value.ledger,
                    semantic_store: value.semantic_store,
                })
            }
        }
    }
}

// Snapshots may be substantially larger than one RPC frame, but they still cross
// a restore boundary and must be structurally bounded before serde can honor any
// attacker-controlled collection length hint.
const MAX_GRAPH_SNAPSHOT_BYTES: usize = 1024 * 1024 * 1024;
const MAX_GRAPH_SNAPSHOT_ITEMS: usize = 16_000_000;
impl GraphSnapshot {
    /// Serialize this snapshot to MessagePack (called OFF the graph lock).
    pub fn to_msgpack(&self) -> Result<Vec<u8>, String> {
        self.validate_schema()?;
        rmp_serde::to_vec_named(self).map_err(|e| e.to_string())
    }

    fn validate_schema(&self) -> Result<(), String> {
        if self.schema_version != GRAPH_SNAPSHOT_SCHEMA_VERSION {
            return Err(format!(
                "unsupported graph snapshot schema version {}; expected {}",
                self.schema_version, GRAPH_SNAPSHOT_SCHEMA_VERSION
            ));
        }
        self.schema_sources.validate()
    }
}

/// Fully validated replacement image built away from the live graph locks.
/// Keeping this preparation result explicit makes the restore boundary's
/// validate/build-before-publish rule visible: `GraphCore::replace_snapshot`
/// only acquires its writer barrier after this value has been constructed.
/// The rows of a snapshot as an image, and its log of changes.
fn image_of(snapshot: GraphSnapshot) -> Result<(Image, Vec<String>), String> {
    snapshot.validate_schema()?;
    let GraphSnapshot {
        schema_version: _,
        schema_sources,
        nodes,
        edges,
        ledger,
        semantic_store,
    } = snapshot;

    // Validate and construct the complete replacement OFF the live graph.
    // A duplicate node or dangling endpoint must leave the prior image intact;
    // clearing first turned a malformed restore into partial data loss.
    let mut topology = Topology::default();
    // A snapshot is by construction a COMPLETE point-in-time node set (unlike a
    // bounded `MaterialPage`), so the bloom guard can be rebuilt fresh and
    // trusted immediately (CONCEPT:MEDULLA-KG.storage.bloom-negative-lookup-guard) — sized off this
    // exact cardinality rather than the prior graph's.
    let node_bloom = medulla_graph_durable_tier::bloom::NodeBloomFilter::new(nodes.len(), 0.01);
    let node_properties = DashMap::with_capacity(nodes.len());
    for (node_id, properties) in nodes {
        if topology.node_map.contains_key(&node_id) {
            return Err(format!("snapshot contains duplicate node '{}'", node_id));
        }
        let index = topology.graph.add_node(node_id.clone());
        topology.node_map.insert(node_id.clone(), index);
        node_bloom.insert(&node_id);
        node_properties.insert(node_id, properties);
    }
    let edge_properties: DashMap<_, Vec<_>> = DashMap::new();
    for (source, target, properties) in edges {
        let source_index = topology
            .node_map
            .get(&source)
            .copied()
            .ok_or_else(|| format!("snapshot edge source '{}' is missing", source))?;
        let target_index = topology
            .node_map
            .get(&target)
            .copied()
            .ok_or_else(|| format!("snapshot edge target '{}' is missing", target))?;
        topology
            .graph
            .add_edge(source_index, target_index, format!("{}:{}", source, target));
        edge_properties
            .entry((source, target))
            .or_default()
            .push(properties);
    }

    let image = Image {
        topo: Arc::new(RwLock::new(topology)),
        node_properties,
        edge_properties,
        semantic_store: Arc::new(RwLock::new(semantic_store)),
        schema_sources: RwLock::new(schema_sources),
        node_bloom: RwLock::new(node_bloom),
        ..Image::empty()
    };
    Ok((image, ledger))
}

/// How far a graph was written ([`GraphCore::writes_seen`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WritesSeen {
    version: u64,
    writes: u64,
}

impl GraphCore {
    // ── Serialization ────────────────────────────────────────────────────

    /// Owned, serializable snapshot of this graph's persistent state. Cheap
    /// relative to serialization (clones the node/edge/ledger/semantic data), so a
    /// checkpoint takes it under a BRIEF lock and serializes OFF the lock.
    /// (CONCEPT:MEDULLA-KG.storage.nonblocking-checkpoint — non-blocking checkpoint, A1)
    pub fn snapshot(&self) -> GraphSnapshot {
        let image = self.image();
        // Hold the topology read lock for the duration: every mutation goes through
        // a write txn (topo.write()), so a read guard excludes all writers and the
        // node/edge/ledger views below are a single consistent point-in-time.
        let _topo = image.topo.read();
        let vectors = image.semantic_store.read();
        self.note_whole_copy();
        // Zero-copy (Phase C-A): clone the Arc POINTERS, not the property bytes —
        // turns the A1-residual ~3s lock-held deep clone of a 450MB graph into a
        // ~µs pointer copy, and removes the transient memory doubling.
        GraphSnapshot {
            schema_version: GRAPH_SNAPSHOT_SCHEMA_VERSION,
            schema_sources: image.schema_sources(),
            nodes: image.nodes(),
            edges: image.edges(),
            ledger: self.ledger.lock().clone(),
            semantic_store: vectors.clone(),
        }
    }

    /// Build an isolated mutable graph from an owned snapshot without copying
    /// property blobs. Mutation gateways use this as their staging image: execute
    /// against the fork, durably commit its resulting snapshot, then publish it to
    /// the live core. The caller-supplied version is the authoritative OCC source
    /// version captured with the snapshot.
    pub fn from_snapshot(snapshot: GraphSnapshot, version: u64) -> Result<Self, String> {
        let (mut image, ledger) = image_of(snapshot)?;
        image.version = version.into();
        image.bloom_complete = true.into();
        let core = Self::with_image(image);
        for row in &core.live().node_properties {
            super::note_policy(&core.names_policy, row.value());
        }
        *core.ledger.lock() = ledger;
        core.node_history.reset(version);
        core.dirty
            .store(false, std::sync::atomic::Ordering::Release);
        Ok(core)
    }

    /// Publish the authoritative version of a newly materialized projection.
    ///
    /// Recovery and graph creation build an unpublished [`GraphCore`] from
    /// durable rows using the ordinary row primitives. Those primitives do not
    /// advance the serving version because replay is not a new mutation. Before
    /// the core becomes visible, its version must therefore adopt the exact
    /// authoritative source watermark. This is a one-shot transition from the
    /// fresh-core version (`0`); refusing any later transition prevents recovery
    /// plumbing from rewinding a live projection.
    #[doc(hidden)]
    pub fn adopt_materialized_version(&self, authoritative_version: u64) -> Result<(), String> {
        let image = self.image();
        if authoritative_version == 0 {
            return Err(
                "materialized version publication requires a committed non-zero version"
                    .to_string(),
            );
        }
        image.version
            .compare_exchange(
                0,
                authoritative_version,
                std::sync::atomic::Ordering::AcqRel,
                std::sync::atomic::Ordering::Acquire,
            )
            .map_err(|current| {
                format!(
                    "materialized version publication requires a fresh projection (current {current}, authoritative {authoritative_version})"
                )
            })?;
        self.dirty
            .store(false, std::sync::atomic::Ordering::Release);
        // The projection was loaded at this version: nothing earlier is retained.
        self.node_history.reset(authoritative_version);
        self.version_commits.reset();
        Ok(())
    }

    /// Atomically replace this core's persistent image while retaining its
    /// read-through, notifier, and index-service attachments. Property `Arc`s are
    /// moved from the staged snapshot, avoiding a second graph-sized byte copy.
    /// Version/dirty publication is intentionally left to the commit gateway.
    pub fn replace_snapshot(&self, snapshot: GraphSnapshot) -> Result<(), String> {
        let (image, ledger) = image_of(snapshot)?;
        self.publish_image(image, Some(ledger), None, None);
        Ok(())
    }

    /// Take over the rows of `filled`, a core of the same graph that a caller loaded page by page
    /// beside this one (MEDULLA-FEDERATED-QUERY-R747.6). Readers see the old rows until the one
    /// moment of the exchange, and no second copy of a row is made. The log of changes stays.
    /// `since` is from before the first page was read: false, and nothing is changed, when
    /// somebody wrote to the graph since.
    pub fn install_loaded_core(
        &self,
        filled: GraphCore,
        committed_version: u64,
        since: &WritesSeen,
    ) -> bool {
        let image = filled.into_image();
        let nodes = &image.node_properties;
        let node_bloom = medulla_graph_durable_tier::bloom::NodeBloomFilter::new(nodes.len(), 0.01);
        for node in nodes {
            node_bloom.insert(node.key());
        }
        *image.node_bloom.write() = node_bloom;
        if !self.publish_image(image, None, Some(committed_version), Some(since)) {
            return false;
        }
        self.show_committed(committed_version);
        true
    }

    /// What was written to the graph so far. Whoever reads the stored rows to install them takes
    /// this first: rows somebody wrote since then can be missing in what was read.
    pub fn writes_seen(&self) -> WritesSeen {
        let (image, _topology) = self.images.write_rows();
        WritesSeen {
            version: image.version.load(std::sync::atomic::Ordering::Acquire),
            writes: self.images.writes(),
        }
    }

    /// Show a validated image in one step, at `version` or at the version shown now. What was
    /// built from the rows is new with it, so nothing of the old image is left. False, and nothing
    /// is changed, when somebody wrote to the graph after `since`.
    fn publish_image(
        &self,
        image: Image,
        ledger: Option<Vec<String>>,
        version: Option<u64>,
        since: Option<&WritesSeen>,
    ) -> bool {
        use std::sync::atomic::Ordering;
        for row in &image.node_properties {
            super::note_policy(&self.names_policy, row.value());
        }
        image.share_with(&self.live());
        self.images.show(image, |shown, next| {
            let now = shown.version.load(Ordering::Acquire);
            let writes = self.images.writes();
            if since.is_some_and(|since| since.version != now || since.writes != writes) {
                return false;
            }
            let version = version.unwrap_or(now);
            *next.version.get_mut() = version;
            // The filter knows the rows of the image. While rows are out of memory the image can
            // lack them, and a miss must go on to the durable tier (MEDULLA-DURABLE-KERNEL-R064.4).
            *next.bloom_complete.get_mut() = self.holds_every_row();
            // The old image's history describes a different image.
            self.node_history.reset(version);
            self.version_commits.reset();
            self.write_log.lost();
            if let Some(ledger) = ledger {
                *self.ledger.lock() = ledger;
            }
            true
        })
    }

    /// Install a staged image at its pre-commit version. The server immediately
    /// calls `mark_dirty()` after this non-awaiting publication step, advancing to
    /// the durable target version and emitting the normal change notification. False, and nothing
    /// is changed, when somebody wrote to the graph after `since`.
    pub fn prepare_snapshot_publish(
        &self,
        snapshot: GraphSnapshot,
        source_version: u64,
        since: &WritesSeen,
    ) -> Result<bool, String> {
        let (image, ledger) = image_of(snapshot)?;
        if !self.publish_image(image, Some(ledger), Some(source_version), Some(since)) {
            return Ok(false);
        }
        self.dirty
            .store(false, std::sync::atomic::Ordering::Release);
        Ok(true)
    }

    /// Reconcile RAM after a retry discovers that durability committed before the
    /// prior process could publish. This does not increment the already-committed
    /// version; it installs that exact version and wakes local subscribers once.
    pub fn install_committed_snapshot(
        &self,
        snapshot: GraphSnapshot,
        committed_version: u64,
    ) -> Result<(), String> {
        let (image, ledger) = image_of(snapshot)?;
        self.publish_image(image, Some(ledger), Some(committed_version), None);
        self.show_committed(committed_version);
        Ok(())
    }

    /// [`Self::install_committed_snapshot`] of rows that were read after `since`. False, and
    /// nothing is changed, when somebody wrote to the graph since then: the rows are to be read
    /// again (MEDULLA-DURABLE-KERNEL-R064.10).
    pub fn install_read_snapshot(
        &self,
        snapshot: GraphSnapshot,
        committed_version: u64,
        since: &WritesSeen,
    ) -> Result<bool, String> {
        let (image, ledger) = image_of(snapshot)?;
        let shown = self.publish_image(image, Some(ledger), Some(committed_version), Some(since));
        if shown {
            self.show_committed(committed_version);
        }
        Ok(shown)
    }

    /// Wake the subscribers once for an image that was just installed.
    fn show_committed(&self, committed_version: u64) {
        self.dirty.store(true, std::sync::atomic::Ordering::Release);
        self.changes.emit(committed_version);
    }

    /// Serialize the rows of the whole graph using the sole current typed MessagePack schema. The
    /// log of changes is no part of an image: it names rows that are gone, and changes that were
    /// taken back (MEDULLA-DURABLE-KERNEL-R064.8).
    pub fn to_msgpack(&self) -> Result<Vec<u8>, String> {
        let mut image = self.snapshot();
        image.ledger.clear();
        image.to_msgpack()
    }

    /// Replace the rows of the graph by those of an image. The log of changes stays: the commit that
    /// installs the image writes a line for each row that differs, so a reader of the log misses
    /// none and sees none vanish.
    pub fn from_msgpack(&self, msgpack: &[u8]) -> Result<(), String> {
        let limits = medulla_types::msgpack::MsgpackLimits::new(
            MAX_GRAPH_SNAPSHOT_BYTES,
            MAX_GRAPH_SNAPSHOT_ITEMS,
            medulla_types::msgpack::DEFAULT_MAX_DEPTH,
        );
        let mut snapshot: GraphSnapshot = medulla_types::msgpack::decode_bounded(msgpack, limits)
            .map_err(|_| {
            "INVALID_ARGUMENT: graph snapshot is invalid or exceeds resource limits".to_string()
        })?;
        snapshot.ledger = self.get_ledger();

        // `replace_snapshot` constructs and validates all topology/property state
        // before touching the live image, so a malformed edge or duplicate id is
        // a fail-closed no-op rather than a partially cleared graph.
        self.replace_snapshot(snapshot).map_err(|_| {
            "INVALID_ARGUMENT: graph snapshot is invalid or exceeds resource limits".to_string()
        })
    }

    // ── Subgraph Extraction ──────────────────────────────────────────────

    /// Extract a subgraph (read view) containing only the specified node IDs.
    pub fn get_subgraph(&self, node_ids: &[String]) -> GraphView {
        let image = self.image();
        let topo = image.topo.read();
        let mut view = GraphView {
            schema_sources: image.schema_sources(),
            ..GraphView::default()
        };
        // Both halves run under the SAME held topology read guard, exactly as the
        // single-body version did — neither takes a lock of its own.
        self.copy_subgraph_nodes(&image, &topo, node_ids, &mut view);
        self.copy_subgraph_edges(&image, &topo, &mut view);
        view
    }

    /// Copy the requested nodes (those that actually exist) into `view`, with
    /// their properties and their point-in-time TBox membership.
    ///
    /// The caller holds the topology READ guard and passes it in as `topo`.
    fn copy_subgraph_nodes(
        &self,
        image: &Image,
        topo: &Topology,
        node_ids: &[String],
        view: &mut GraphView,
    ) {
        for nid in node_ids {
            if !topo.node_map.contains_key(nid) || view.node_map.contains_key(nid) {
                continue;
            }
            let new_idx = view.graph.add_node(nid.clone());
            view.node_map.insert(nid.clone(), new_idx);
            if let Some(props) = image.node_properties.get(nid) {
                view.node_properties.insert(nid.clone(), props.clone());
            }
            // BUG A3: point-in-time TBox membership for this induced
            // subgraph, consulted by `filter_view`.
            if self.is_schema_node(nid) {
                view.schema_node_ids.insert(nid.clone());
            }
        }
    }

    /// Copy the induced edges into `view` by walking only the OUTGOING adjacency
    /// of the selected nodes, instead of scanning the complete edge-property map.
    /// Parallel topology edges share one endpoint property vector, so each
    /// endpoint pair is visited once.
    ///
    /// The caller holds the topology READ guard and passes it in as `topo`. The
    /// selected ids are materialised first so the per-pair copy can take `view`
    /// mutably.
    fn copy_subgraph_edges(&self, image: &Image, topo: &Topology, view: &mut GraphView) {
        let mut seen_pairs = std::collections::HashSet::new();
        let sources: Vec<String> = view.node_map.keys().cloned().collect();
        for src in &sources {
            let Some(&source_index) = topo.node_map.get(src) else {
                continue;
            };
            for edge in topo
                .graph
                .edges_directed(source_index, petgraph::Direction::Outgoing)
            {
                let tgt = &topo.graph[edge.target()];
                if !view.node_map.contains_key(tgt)
                    || !seen_pairs.insert((src.clone(), tgt.clone()))
                {
                    continue;
                }
                self.copy_subgraph_edge_pair(image, src, tgt, view);
            }
        }
    }

    /// Copy every parallel edge blob between one selected `(src, tgt)` pair.
    fn copy_subgraph_edge_pair(&self, image: &Image, src: &str, tgt: &str, view: &mut GraphView) {
        let Some(props) = image
            .edge_properties
            .get(&(src.to_string(), tgt.to_string()))
        else {
            return;
        };
        let (Some(&s), Some(&t)) = (view.node_map.get(src), view.node_map.get(tgt)) else {
            return;
        };
        for prop in props.iter() {
            view.graph.add_edge(s, t, format!("{}:{}", src, tgt));
            view.edge_properties
                .entry((src.to_string(), tgt.to_string()))
                .or_default()
                .push(prop.clone());
        }
    }

    // ── Read-Only Compute Snapshots (CONCEPT:MEDULLA-KG.txn.per-graph-write-isolation) ────────────────────
    // CPU-heavy read-only algorithms must not run while holding a graph lock —
    // they would starve writers for the whole computation. These snapshots take a
    // cheap O(V+E) structural copy under the topology READ lock (concurrent with
    // other readers; excludes only structural writers) into an unlocked
    // `GraphView`, so the algorithm runs on the blocking pool with no lock held.
    // The ledger and embedding store are never copied — algorithms don't read them.

    /// Topology-only snapshot: petgraph structure + id↔index map. For algorithms
    /// that read only the graph shape (PageRank, betweenness, community detection,
    /// graph coloring, …).
    pub fn topology_snapshot(&self) -> GraphView {
        let image = self.image();
        let topo = image.topo.read();
        GraphView {
            graph: topo.graph.clone(),
            node_map: topo.node_map.clone(),
            node_properties: HashMap::new(),
            edge_properties: HashMap::new(),
            schema_sources: image.schema_sources(),
            plan_stats_memo: OnceLock::new(),
            label_index_memo: OnceLock::new(),
            triple_index_memo: OnceLock::new(),
            distinct_stats_memo: OnceLock::new(),
            // No version captured alongside this snapshot (unlike `analysis_snapshot_versioned`),
            // so a freshly materialized projection couldn't be soundly stamped — omit the handle;
            // a `gds.*` procedure over this view just always re-projects.
            #[cfg(feature = "result-cache")]
            projection_scope: None,
            // No property blobs at all in this snapshot, so nothing for
            // `filter_view` to row-filter here (BUG A3) — empty, not omitted.
            schema_node_ids: std::collections::HashSet::new(),
            // perf/row-visibility-index: same reasoning as `schema_node_ids`
            // immediately above — no property blobs here for `can_see_node` to
            // decide visibility over, so nothing to carry. (`can_see_node`'s
            // missing-entry fallback also makes this safe even if it were used.)
            #[cfg(feature = "security")]
            visibility_index: HashMap::new(),
            reader: String::new(),
            kept_until_ms: self.kept_until_ms,
            hidden_units: self.hidden_units,
            tenant_reach: self.tenant_reach.clone(),
            present: None,
        }
    }

    /// Topology + property-blob snapshot (still no ledger / embedding store). For
    /// algorithms that also read node/edge property blobs: MST edge weights, VF2
    /// matching, similarity edges, lifecycle metrics.
    pub fn analysis_snapshot(&self) -> GraphView {
        let image = self.image();
        let topo = image.topo.read();
        self.note_whole_copy();
        GraphView {
            graph: topo.graph.clone(),
            node_map: topo.node_map.clone(),
            node_properties: image
                .node_properties
                .iter()
                .map(|e| (e.key().clone(), e.value().clone()))
                .collect(),
            edge_properties: image
                .edge_properties
                .iter()
                .map(|e| (e.key().clone(), e.value().clone()))
                .collect(),
            schema_sources: image.schema_sources(),
            plan_stats_memo: OnceLock::new(),
            label_index_memo: OnceLock::new(),
            triple_index_memo: OnceLock::new(),
            distinct_stats_memo: OnceLock::new(),
            // No version captured alongside this snapshot — see `topology_snapshot`'s identical
            // note. Callers that need named-projection reuse must use
            // `analysis_snapshot_versioned` instead.
            #[cfg(feature = "result-cache")]
            projection_scope: None,
            // BUG A3: point-in-time TBox membership, consulted by `filter_view`.
            schema_node_ids: self.live_schema_node_ids(),
            // perf/row-visibility-index: point-in-time RLS visibility for every
            // node above, consulted by `can_see_node`/`filter_view` — see
            // `GraphView::visibility_index`'s doc.
            #[cfg(feature = "security")]
            visibility_index: self.live_visibility_index(&image),
            reader: String::new(),
            kept_until_ms: self.kept_until_ms,
            hidden_units: self.hidden_units,
            tenant_reach: self.tenant_reach.clone(),
            present: self.present_view(&image),
        }
    }

    /// The rows of now that say what the rows of `older`, the image a request goes on reading, still
    /// show: the same rows by their ids, and the rows that give rights. The rest of the graph stays
    /// uncopied, since the request does not read it.
    fn present_view(&self, older: &Image) -> Option<Arc<GraphView>> {
        if !self.is_superseded() {
            return None;
        }
        let image = medulla_semantic_index::unreadable::at_present(|| self.image());
        let topo = image.topo.read();
        let mut view = GraphView {
            schema_node_ids: self.live_schema_node_ids(),
            ..GraphView::default()
        };
        for id in topo.node_map.keys() {
            let blob = image.node_properties.get(id).map(|blob| Arc::clone(&blob));
            let gives_rights = |blob: &Arc<Vec<u8>>| crate::rls::gives_rights(id, blob);
            if older.node_properties.contains_key(id) || blob.as_ref().is_some_and(gives_rights) {
                let index = view.graph.add_node(id.clone());
                view.node_map.insert(id.clone(), index);
                // A row whose content does not come stays in the view without it, and is hidden.
                if let Some(blob) = blob {
                    view.node_properties.insert(id.clone(), blob);
                }
            }
        }
        Some(Arc::new(view))
    }

    /// The rows `wanted_node` and `wanted_edge` name, at one point in time and without the
    /// topology. What is derived from few rows of a large graph copies those alone
    /// (MEDULLA-FEDERATED-QUERY-R747.6).
    pub fn rows_snapshot(
        &self,
        wanted_node: impl Fn(&[u8]) -> bool,
        wanted_edge: impl Fn(&[u8]) -> bool,
    ) -> GraphView {
        let image = self.image();
        let _topology = image.topo.read();
        GraphView {
            node_properties: image
                .node_properties
                .iter()
                .filter(|row| wanted_node(row.value()))
                .map(|row| (row.key().clone(), row.value().clone()))
                .collect(),
            edge_properties: image
                .edge_properties
                .iter()
                .filter(|row| row.value().iter().any(|version| wanted_edge(version)))
                .map(|row| (row.key().clone(), row.value().clone()))
                .collect(),
            ..GraphView::default()
        }
    }

    /// An [`analysis_snapshot`](Self::analysis_snapshot) paired with the OCC
    /// `version()` read UNDER the same topology read lock (CONCEPT:MEDULLA-KG.coordination.distributed-cache-coherence). Taking
    /// both atomically lets the result cache store a query's bytes under exactly the
    /// version the snapshot reflects: a topology write bumps `version` via
    /// `mark_dirty` only while holding the topo WRITE lock, mutually exclusive with
    /// the read lock held here — so the `(view, version)` pair is point-in-time
    /// consistent and a cache entry can never claim a version newer than its data.
    #[cfg(feature = "result-cache")]
    pub fn analysis_snapshot_versioned(&self) -> (GraphView, u64) {
        let image = self.image();
        let topo = image.topo.read();
        self.note_whole_copy();
        let version = image.version();
        let view = GraphView {
            graph: topo.graph.clone(),
            node_map: topo.node_map.clone(),
            node_properties: image
                .node_properties
                .iter()
                .map(|e| (e.key().clone(), e.value().clone()))
                .collect(),
            edge_properties: image
                .edge_properties
                .iter()
                .map(|e| (e.key().clone(), e.value().clone()))
                .collect(),
            schema_sources: image.schema_sources(),
            plan_stats_memo: OnceLock::new(),
            label_index_memo: OnceLock::new(),
            triple_index_memo: OnceLock::new(),
            distinct_stats_memo: OnceLock::new(),
            // CONCEPT:MEDULLA-KG.query.named-graph-projection-catalog (W4.5/N5) — hand this view a
            // SHARED handle (Arc clones — the same live objects, not forks) to the graph's named
            // projection catalog + the dependency clock that validates it, stamped with the SAME
            // `version` just read atomically above. This is the ONE snapshot constructor that
            // populates it (see `ProjectionScope`'s doc for why the others deliberately don't).
            projection_scope: (!self.is_superseded()).then(|| ProjectionScope {
                catalog: Arc::clone(&image.graph_projections),
                dep_clock: Arc::clone(&image.dep_clock),
                version,
            }),
            // BUG A3: point-in-time TBox membership, consulted by `filter_view`.
            schema_node_ids: self.live_schema_node_ids(),
            // perf/row-visibility-index: same as `analysis_snapshot` — see
            // `GraphView::visibility_index`'s doc.
            #[cfg(feature = "security")]
            visibility_index: self.live_visibility_index(&image),
            reader: String::new(),
            kept_until_ms: self.kept_until_ms,
            hidden_units: self.hidden_units,
            tenant_reach: self.tenant_reach.clone(),
            present: self.present_view(&image),
        };
        (view, version)
    }
}
