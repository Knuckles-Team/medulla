//! Digest-authenticated affected-row image for complex MutationBatch commits.
//!
//! Runtime-derived mutations still execute against an isolated graph so their
//! result is known before durability, but persistence receives only this bounded
//! row delta rather than a serialized copy of every node, edge and embedding.

use std::borrow::Cow;
#[cfg(test)]
use std::collections::BTreeMap;
use std::collections::{BTreeSet, HashMap};

use serde::{Deserialize, Serialize};

use crate::graph::{GraphCore, GraphSnapshot, GraphTxn};
use crate::protocol::Method;
use medulla_graph_core::index::{ChangeSet, NodeChange, PreparedDelta};
use medulla_graph_schema_sources::GraphSchemaSources;
use medulla_semantic_index::semantic::SemanticStore;

/// The algorithm tag for row deltas that carry schema-source updates.
pub const ROW_DELTA_ALGORITHM: &str = "sha256-row-delta-schema-sources";
/// The algorithm tag of a delta committed as ordered, bounded segments in one owner
/// transaction (MEDULLA-DURABLE-KERNEL-R879.1). Its descriptor digest is the SHA-256 of the
/// segment bytes concatenated in order, computed while streaming.
pub const ROW_DELTA_SEGMENTED_ALGORITHM: &str = "row-delta-segmented-v1";

/// An ordered source of encoded [`GraphRowDelta`] segments. Each segment is at most
/// `MAX_MUTATION_WRITE_BYTES`; the source yields `None` after the last one. The source owns
/// whatever it reads from, so the writer thread can hold it for the length of one commit.
pub trait StagedDeltaSource: Send {
    /// The next encoded segment, or `None` when the delta is complete.
    fn next_segment(&mut self) -> Result<Option<Vec<u8>>, String>;

    /// The most bytes all segments together may hold (the knob `graph.staged_commit_max_bytes`);
    /// the commit refuses `STAGED_COMMIT_TOO_LARGE` once the running total passes it.
    fn max_total_bytes(&self) -> u64;
}

/// A segment source shared with the writer thread for exactly one commit.
pub type StagedDeltaHandle = std::sync::Arc<std::sync::Mutex<Box<dyn StagedDeltaSource>>>;

/// The running digest and byte total of a segmented delta.
#[derive(Default)]
pub struct SegmentDigest {
    hasher: sha2::Sha256,
    bytes: u64,
}

impl SegmentDigest {
    /// A digest of no segments yet.
    pub fn new() -> Self {
        Self::default()
    }

    /// Add one segment, refusing one above the single-write budget.
    pub fn push(&mut self, segment: &[u8]) -> Result<(), String> {
        use sha2::Digest;
        if segment.len() > medulla_mutation_types::mutation_scope::MAX_MUTATION_WRITE_BYTES {
            return Err("a staged delta segment exceeds the single-write budget".to_string());
        }
        self.hasher.update(segment);
        self.bytes = self
            .bytes
            .checked_add(segment.len() as u64)
            .ok_or_else(|| "staged delta byte total overflow".to_string())?;
        Ok(())
    }

    /// Bytes pushed so far.
    pub fn bytes(&self) -> u64 {
        self.bytes
    }

    /// The lower-case hex digest of the segments pushed.
    pub fn finish(self) -> String {
        use sha2::Digest;
        hex::encode(self.hasher.finalize())
    }
}

const ROW_DELTA_VERSION: u16 = 4;
const MAX_DELTA_OPERATIONS: usize = 1_000_000;

fn deserialize_required_option<'de, D, T>(deserializer: D) -> Result<Option<T>, D::Error>
where
    D: serde::Deserializer<'de>,
    T: serde::Deserialize<'de>,
{
    <Option<T> as serde::Deserialize>::deserialize(deserializer)
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
/// The row-level difference between two graph snapshots, replayable as mutations.
pub struct GraphRowDelta {
    schema_version: u16,
    operations: Vec<Method>,
    /// Whether an `AddNode` of `operations` replaces a node the `before` image already held.
    /// Known only where the delta is computed ([`Self::between`]); never serialized, so a
    /// decoded delta reports `false` (a replayed commit reproduces its recorded wakeup instead).
    #[serde(skip)]
    replaces_existing_node: bool,
    /// The write emptied the mutation ledger of the graph. That ledger lives in memory alone:
    /// the graph writes its entries itself when it applies the operations.
    clears_ledger: bool,
    /// Authoritative graph-control transition. `None` means unchanged; `Some`
    /// may carry an empty dynamic map, which is how detaching the final source
    /// is represented without ambiguity.
    #[serde(deserialize_with = "deserialize_required_option")]
    schema_sources: Option<std::sync::Arc<GraphSchemaSources>>,
}

impl GraphRowDelta {
    /// The delta that turns `before` into `after`.
    pub fn between(before: &GraphSnapshot, after: &GraphSnapshot) -> Result<Self, String> {
        let nodes = SnapshotPair::new(node_rows(before), node_rows(after));
        let embeddings = SnapshotPair::new(embedding_rows(before), embedding_rows(after));
        let removals = NodeRemovals::between(&nodes, &embeddings);
        let mut operations = Vec::new();
        push_node_operations(&mut operations, &nodes, &removals);
        push_edge_operations(&mut operations, before, after, &removals);
        push_embedding_operations(&mut operations, &embeddings);
        let replaces_existing_node = operations.iter().any(|operation| {
            matches!(operation, Method::AddNode { node_id, .. } if nodes.before.contains_key(node_id.as_str()))
        });
        let delta = Self {
            schema_version: ROW_DELTA_VERSION,
            operations,
            replaces_existing_node,
            clears_ledger: after.ledger.is_empty() && !before.ledger.is_empty(),
            schema_sources: schema_sources_delta(before, after),
        };
        delta.validate()?;
        Ok(delta)
    }

    /// Check the delta is internally consistent before it is stored or applied.
    pub fn validate(&self) -> Result<(), String> {
        if self.schema_version != ROW_DELTA_VERSION {
            return Err("unsupported graph row-delta version".to_string());
        }
        if self.operations.len() > MAX_DELTA_OPERATIONS {
            return Err("graph row delta exceeds the operation limit".to_string());
        }
        if self.operations.iter().any(|method| {
            !matches!(
                method,
                Method::AddNode { .. }
                    | Method::RemoveNode { .. }
                    | Method::AddEdge { .. }
                    | Method::RemoveEdge { .. }
                    | Method::AddEmbedding { .. }
                    | Method::DeclareEmbeddingSpace { .. }
            )
        }) {
            return Err("graph row delta contains a non-row operation".to_string());
        }
        validate_schema_sources_update(self.schema_sources.as_ref())
    }

    /// Whether an `AddNode` of this delta replaces a node the `before` image already held. The
    /// source-dirty wakeup reads it: a node that moves off a bound type leaves no before image
    /// in its `AddNode`, so the commit wakes every bound source of the graph.
    pub fn replaces_existing_node(&self) -> bool {
        self.replaces_existing_node
    }

    /// This delta with `operations` in place of its own; its other parts stay.
    pub fn with_operations(mut self, operations: Vec<Method>) -> Result<Self, String> {
        self.operations = operations;
        self.validate()?;
        Ok(self)
    }

    /// The mutations this delta replays.
    pub fn operations(&self) -> &[Method] {
        &self.operations
    }

    /// Whether the write emptied the mutation ledger.
    pub fn clears_ledger(&self) -> bool {
        self.clears_ledger
    }

    /// The schema-source set this delta installs, if any.
    pub fn schema_sources_update(&self) -> Option<&std::sync::Arc<GraphSchemaSources>> {
        self.schema_sources.as_ref()
    }

    /// Whether applying this delta keeps node-derived indexes valid without a rebuild.
    pub fn preserves_node_derived_indexes(&self) -> bool {
        self.operations.iter().all(|method| {
            matches!(
                method,
                Method::AddEdge { .. }
                    | Method::RemoveEdge { .. }
                    | Method::AddEmbedding { .. }
                    | Method::DeclareEmbeddingSpace { .. }
            )
        })
    }

    /// Encode the delta as MessagePack.
    pub fn to_msgpack(&self) -> Result<Vec<u8>, String> {
        rmp_serde::to_vec_named(self).map_err(|error| error.to_string())
    }

    /// Decode a delta from MessagePack.
    pub fn from_msgpack(bytes: &[u8]) -> Result<Self, String> {
        let delta: Self = rmp_serde::from_slice(bytes).map_err(|error| error.to_string())?;
        delta.validate()?;
        Ok(delta)
    }

    /// Apply the delta to `core`.
    pub fn apply_to(&self, core: &GraphCore) -> Result<(), String> {
        let mut transaction = core.txn();
        ensure_final_edge_endpoints([self], &transaction)?;
        let mut semantic = core.semantic_store.write();
        for method in &self.operations {
            apply_row_operation(&mut transaction, &mut semantic, method)?;
        }
        drop(semantic);
        drop(transaction);
        self.install_beside_the_rows(core);
        Ok(())
    }

    /// What the delta changes beside the rows of nodes and edges.
    fn install_beside_the_rows(&self, core: &GraphCore) {
        if self.clears_ledger {
            core.clear_ledger();
        }
        if let Some(sources) = self.schema_sources_update() {
            core.install_schema_sources(std::sync::Arc::clone(sources));
        }
    }

    /// Apply the delta to the serving graph `core`, whose version it then makes `version`: the
    /// indexes of `core` are brought to that version row by row, under the lock the rows are
    /// written under, and are not built again from the whole graph at the next read
    /// (MEDULLA-DURABLE-KERNEL-R064.4). The caller publishes the version.
    pub fn publish_to(&self, core: &GraphCore, version: u64) -> Result<(), String> {
        GroupPublication::of(core, vec![Cow::Borrowed(self)]).show(core, version)
    }
}

/// The rows of the commits of one graph that follow each other, which readers see in one step
/// (MEDULLA-TYPED-PACKS-R106.36). A single commit is a group of one: there is no other way to
/// publish a row delta.
pub struct GroupPublication<'d> {
    /// One for each commit, in the order of the commits.
    deltas: Vec<Cow<'d, GraphRowDelta>>,
    /// The rows as the last commit leaves them, each once.
    change: ChangeSet,
    /// Whether a commit takes a row out that is there again after the last one. To an index such
    /// a row is a removal that comes after the write, so the indexes are left behind and the new
    /// version retires them.
    rewrites: bool,
}

impl<'d> GroupPublication<'d> {
    /// The publication of `deltas`, in their order, over the rows that `core` shows now.
    pub fn of(core: &GraphCore, deltas: Vec<Cow<'d, GraphRowDelta>>) -> Self {
        let content = core.wants_change_content();
        let mut last = std::collections::BTreeMap::new();
        let mut taken_out = BTreeSet::new();
        for method in deltas.iter().flat_map(|delta| &delta.operations) {
            match method {
                Method::AddNode {
                    node_id,
                    properties_msgpack,
                } => {
                    last.insert(node_id, Some(properties_msgpack));
                }
                Method::RemoveNode { node_id } => {
                    last.insert(node_id, None);
                    taken_out.insert(node_id);
                }
                _ => {}
            }
        }
        let mut change = ChangeSet::new();
        let mut rewrites = false;
        for (id, row) in last {
            let Some(row) = row else {
                change.removed_nodes.push(id.clone());
                continue;
            };
            rewrites |= taken_out.contains(id);
            change.added_nodes.push(if content {
                NodeChange::with_properties(id.clone(), row.clone())
            } else {
                NodeChange::new(id.clone())
            });
        }
        Self {
            deltas,
            change,
            rewrites,
        }
    }

    /// Write the index entries where no reader finds them.
    pub fn prepare(&mut self, core: &GraphCore) {
        if !self.rewrites {
            self.change.prepared = Some(PreparedDelta::next());
            core.indexes().prepare_server_indexes(&self.change);
        }
    }

    /// The commits are durable, or none of them is and the publication is given up.
    pub fn settle(&self, core: &GraphCore, durable: bool) {
        if let Some(prepared) = self.change.prepared {
            core.indexes().settle_prepared(prepared, durable);
        }
    }

    /// Show the rows and index entries of all commits; the first made `core` the version `first`,
    /// and each of the others the next one. A refusal leaves `core` as it was.
    pub fn publish_to(self, core: &GraphCore, first: u64) -> Result<(), String> {
        let last = self.last_version(first)?;
        self.show(core, first)?;
        if !core.mark_dirty_through(first, last) {
            // It was accounted before its rows were here: an answer kept since then holds this
            // version with the rows of the one before.
            core.note_unversioned_change();
        }
        Ok(())
    }

    fn last_version(&self, first: u64) -> Result<u64, String> {
        let commits = u64::try_from(self.deltas.len()).map_err(|error| error.to_string())?;
        commits
            .checked_sub(1)
            .and_then(|others| first.checked_add(others))
            .ok_or_else(|| "a publication without a commit, or past the last version".to_string())
    }

    /// [`Self::publish_to`] without the last version, which the caller publishes.
    fn show(mut self, core: &GraphCore, first: u64) -> Result<(), String> {
        let last = self.last_version(first)?;
        let mut transaction = core.txn();
        let held = std::time::Instant::now();
        ensure_final_edge_endpoints(self.deltas.iter().map(Cow::as_ref), &transaction)?;
        self.capture_replaced_rows(&transaction);
        let mut semantic = core.semantic_store.write();
        for (version, delta) in (first..=last).zip(&self.deltas) {
            for method in &delta.operations {
                note_edge_operation(&mut self.change, &transaction, method);
                apply_row_operation(&mut transaction, &mut semantic, method)?;
            }
            if version != last {
                core.record_passed_version(version);
            }
        }
        drop(semantic);
        if !self.rewrites {
            let began = std::time::Instant::now();
            core.maintain_indexes_at(
                &self.change,
                last,
                transaction.node_count(),
                transaction.edge_count(),
            );
            crate::commit_clock::note(crate::commit_clock::Stage::Indexes, began.elapsed());
        }
        drop(transaction);
        crate::commit_clock::note(crate::commit_clock::Stage::Hold, held.elapsed());
        for delta in &self.deltas {
            delta.install_beside_the_rows(core);
        }
        Ok(())
    }

    /// Keep the rows as they were before the first commit, for the indexes.
    fn capture_replaced_rows(&mut self, transaction: &GraphTxn<'_>) {
        let added: Vec<String> = self
            .change
            .added_nodes
            .iter()
            .map(|n| n.id.clone())
            .collect();
        for id in &added {
            transaction.record_replaced_image(&mut self.change, id);
        }
        for id in &self.change.removed_nodes {
            // A row that only a commit of this group added has no entry in any index.
            if let Some(row) = transaction.get_node_properties(id) {
                self.change.removed_node_props.insert(id.clone(), row);
            }
        }
    }
}

fn validate_schema_sources_update(
    sources: Option<&std::sync::Arc<GraphSchemaSources>>,
) -> Result<(), String> {
    if let Some(sources) = sources {
        sources.validate()?;
    }
    Ok(())
}

/// The before/after images of one keyed row family.
struct SnapshotPair<T> {
    before: T,
    after: T,
}

impl<T> SnapshotPair<T> {
    pub fn new(before: T, after: T) -> Self {
        Self { before, after }
    }
}

type NodeRows<'a> = HashMap<&'a str, &'a [u8]>;
type EmbeddingRows = HashMap<String, Vec<f32>>;

fn node_rows(snapshot: &GraphSnapshot) -> NodeRows<'_> {
    snapshot
        .nodes
        .iter()
        .map(|(id, properties)| (id.as_str(), properties.as_slice()))
        .collect()
}

fn embedding_rows(snapshot: &GraphSnapshot) -> EmbeddingRows {
    snapshot
        .semantic_store
        .embeddings_snapshot()
        .into_iter()
        .collect()
}

/// Nodes the delta removes, and the subset it must reinsert.
///
/// Removing an embedding while retaining its node is represented using the
/// existing atomic row vocabulary: remove/reinsert that node, then restore its
/// incident edges. RemoveNode already owns semantic cleanup.
struct NodeRemovals {
    removed: BTreeSet<String>,
    forced_replacements: BTreeSet<String>,
}

impl NodeRemovals {
    fn between(
        nodes: &SnapshotPair<NodeRows<'_>>,
        embeddings: &SnapshotPair<EmbeddingRows>,
    ) -> Self {
        let semantic_removals: BTreeSet<String> = embeddings
            .before
            .keys()
            .filter(|node_id| !embeddings.after.contains_key(*node_id))
            .cloned()
            .collect();
        let forced_replacements = semantic_removals
            .iter()
            .filter(|node_id| nodes.after.contains_key(node_id.as_str()))
            .cloned()
            .collect();
        let mut removed: BTreeSet<String> = nodes
            .before
            .keys()
            .filter(|node_id| !nodes.after.contains_key(**node_id))
            .map(|node_id| (*node_id).to_string())
            .collect();
        removed.extend(semantic_removals);
        Self {
            removed,
            forced_replacements,
        }
    }

    fn touches_edge(&self, (source, target): &(String, String)) -> bool {
        self.forced_replacements.contains(source) || self.forced_replacements.contains(target)
    }

    fn removes_endpoint_of(&self, source: &str, target: &str) -> bool {
        self.removed.contains(source) || self.removed.contains(target)
    }
}

fn push_node_operations(
    operations: &mut Vec<Method>,
    nodes: &SnapshotPair<NodeRows<'_>>,
    removals: &NodeRemovals,
) {
    operations.extend(removals.removed.iter().map(|node_id| Method::RemoveNode {
        node_id: node_id.clone(),
    }));
    // The write of a memory moves the counter of its tenant. The counter row holds the total
    // after all of them, so it comes last (MEDULLA-DECISION-ENGINE-R154.1).
    let counter = medulla_graph_core::graph::txn_nodes::MEMORY_USAGE_PREFIX;
    let changed_nodes: BTreeSet<(bool, &str)> = nodes
        .after
        .iter()
        .filter_map(|(node_id, properties)| {
            let changed = nodes
                .before
                .get(node_id)
                .is_none_or(|previous| *previous != *properties);
            (changed || removals.forced_replacements.contains(*node_id))
                .then_some((node_id.starts_with(counter), *node_id))
        })
        .collect();
    operations.extend(
        changed_nodes
            .into_iter()
            .map(|(_, node_id)| Method::AddNode {
                node_id: node_id.to_string(),
                properties_msgpack: nodes.after[node_id].to_vec(),
            }),
    );
}

fn push_edge_operations(
    operations: &mut Vec<Method>,
    before: &GraphSnapshot,
    after: &GraphSnapshot,
    removals: &NodeRemovals,
) {
    let edges = SnapshotPair::new(edge_groups(before), edge_groups(after));
    let edge_keys: BTreeSet<_> = edges
        .before
        .keys()
        .chain(edges.after.keys())
        .filter(|key| edges.before.get(*key) != edges.after.get(*key) || removals.touches_edge(key))
        .cloned()
        .collect();
    for key in edge_keys {
        let (source, target) = &key;
        if edges.before.contains_key(&key) && !removals.removes_endpoint_of(source, target) {
            operations.push(Method::RemoveEdge {
                source_id: source.clone(),
                target_id: target.clone(),
                relationship: None,
            });
        }
        let added = edges.after.get(&key).into_iter().flatten();
        operations.extend(added.map(|properties| Method::AddEdge {
            source_id: source.clone(),
            target_id: target.clone(),
            properties_msgpack: properties.clone(),
        }));
    }
}

fn push_embedding_operations(
    operations: &mut Vec<Method>,
    embeddings: &SnapshotPair<EmbeddingRows>,
) {
    let changed_embeddings: BTreeSet<&str> = embeddings
        .after
        .iter()
        .filter_map(|(node_id, embedding)| {
            embeddings
                .before
                .get(node_id)
                .is_none_or(|previous| !same_embedding(previous, embedding))
                .then_some(node_id.as_str())
        })
        .collect();
    operations.extend(
        changed_embeddings
            .into_iter()
            .map(|node_id| Method::AddEmbedding {
                node_id: node_id.to_string(),
                embedding: embeddings.after[node_id].clone(),
            }),
    );
}

fn schema_sources_delta(
    before: &GraphSnapshot,
    after: &GraphSnapshot,
) -> Option<std::sync::Arc<GraphSchemaSources>> {
    if before.schema_sources == after.schema_sources {
        return None;
    }
    Some(std::sync::Arc::clone(&after.schema_sources))
}

/// Every added edge must have both endpoints present once the delta applies:
/// added by this delta, or already present and not removed by it.
fn ensure_final_edge_endpoints<'d>(
    deltas: impl IntoIterator<Item = &'d GraphRowDelta>,
    transaction: &GraphTxn<'_>,
) -> Result<(), String> {
    // What the deltas so far made of a node: there, or not.
    let mut so_far: HashMap<&str, bool> = HashMap::new();
    for delta in deltas {
        let (added, removed) = node_row_ids(&delta.operations);
        so_far.extend(removed.into_iter().map(|node| (node, false)));
        so_far.extend(added.into_iter().map(|node| (node, true)));
        let there = |node: &str| {
            let known = so_far.get(node).copied();
            known.unwrap_or_else(|| transaction.has_node(node))
        };
        let missing = |method: &Method| {
            matches!(method, Method::AddEdge { source_id, target_id, .. }
                if !there(source_id) || !there(target_id))
        };
        if delta.operations.iter().any(missing) {
            return Err("graph row delta edge has a missing final endpoint".to_string());
        }
    }
    Ok(())
}

/// The node ids this delta adds and removes.
fn node_row_ids(operations: &[Method]) -> (BTreeSet<&str>, BTreeSet<&str>) {
    let mut added = BTreeSet::new();
    let mut removed = BTreeSet::new();
    for method in operations {
        if let Method::AddNode { node_id, .. } = method {
            added.insert(node_id.as_str());
        } else if let Method::RemoveNode { node_id } = method {
            removed.insert(node_id.as_str());
        }
    }
    (added, removed)
}

/// Record in `change` the edges that `method` is about to add or take out of `transaction`.
fn note_edge_operation(change: &mut ChangeSet, transaction: &GraphTxn<'_>, method: &Method) {
    match method {
        Method::RemoveNode { node_id } => {
            let incident = transaction.incident_edge_rels(node_id);
            change.removed_edge_rels.merge(incident);
        }
        Method::AddEdge {
            source_id,
            target_id,
            ..
        } => change.record_add_edge(source_id.clone(), target_id.clone()),
        Method::RemoveEdge {
            source_id,
            target_id,
            ..
        } => change.record_remove_edge_captured(
            source_id.clone(),
            target_id.clone(),
            transaction.edge_rels(source_id, target_id),
        ),
        _ => {}
    }
}

fn apply_row_operation(
    transaction: &mut GraphTxn<'_>,
    semantic: &mut SemanticStore,
    method: &Method,
) -> Result<(), String> {
    match method {
        Method::AddNode {
            node_id,
            properties_msgpack,
        } => transaction.add_node(node_id.clone(), properties_msgpack.clone()),
        Method::RemoveNode { node_id } => {
            transaction.remove_node(node_id.clone());
            semantic.remove_embedding(node_id);
        }
        Method::AddEdge {
            source_id,
            target_id,
            properties_msgpack,
        } => transaction.add_edge(
            source_id.clone(),
            target_id.clone(),
            properties_msgpack.clone(),
        )?,
        Method::RemoveEdge {
            source_id,
            target_id,
            relationship,
        } => transaction.remove_edge_scoped(
            source_id.clone(),
            target_id.clone(),
            relationship.as_deref(),
        ),
        Method::AddEmbedding { node_id, embedding } => semantic
            .add_embedding(node_id.clone(), embedding.clone())
            .map_err(|error| error.to_string())?,
        Method::DeclareEmbeddingSpace {
            space,
            replace_vectors,
        } => semantic.declare(space, *replace_vectors)?,
        _ => return Err("graph row delta contains a non-projectable operation".to_string()),
    }
    Ok(())
}

fn edge_groups(snapshot: &GraphSnapshot) -> HashMap<(String, String), Vec<Vec<u8>>> {
    let mut groups = HashMap::new();
    for (source, target, properties) in &snapshot.edges {
        groups
            .entry((source.clone(), target.clone()))
            .or_insert_with(Vec::new)
            .push(properties.as_ref().clone());
    }
    groups
}

fn same_embedding(left: &[f32], right: &[f32]) -> bool {
    left.len() == right.len()
        && left
            .iter()
            .zip(right)
            .all(|(left, right)| left.to_bits() == right.to_bits())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn install_operator(core: &GraphCore, shapes: &str) {
        let mut sources = (*core.schema_sources()).clone();
        sources
            .attach_dynamic(
                medulla_graph_schema_sources::OPERATOR_SOURCE_ID.to_string(),
                medulla_graph_schema_sources::GraphSchemaSource::new(
                    medulla_graph_schema_sources::SchemaSourceOrigin::Operator,
                    Some(std::sync::Arc::from(shapes)),
                    None,
                    0,
                )
                .unwrap(),
            )
            .unwrap();
        core.install_schema_sources(std::sync::Arc::new(sources));
    }

    fn props(value: serde_json::Value) -> Vec<u8> {
        rmp_serde::to_vec_named(&value).unwrap()
    }

    #[test]
    fn delta_replays_nodes_parallel_edges_and_embeddings() {
        let before = GraphCore::new();
        before.add_node("a".into(), props(serde_json::json!({"v": 1})));
        before.add_node("b".into(), props(serde_json::json!({"v": 2})));
        for index in 0..128 {
            before.add_node(
                format!("untouched-{index:03}"),
                props(serde_json::json!({"payload": "unchanged", "index": index})),
            );
        }
        before
            .add_edge("a".into(), "b".into(), props(serde_json::json!({"n": 1})))
            .unwrap();
        before
            .semantic_store
            .write()
            .add_embedding("a".into(), vec![1.0, 0.0])
            .unwrap();
        let before_snapshot = before.snapshot();

        let after = GraphCore::from_snapshot(before_snapshot.clone(), 0).unwrap();
        after.add_node("a".into(), props(serde_json::json!({"v": 3})));
        after
            .add_edge("a".into(), "b".into(), props(serde_json::json!({"n": 2})))
            .unwrap();
        after
            .semantic_store
            .write()
            .add_embedding("a".into(), vec![0.0, 1.0])
            .unwrap();
        let after_snapshot = after.snapshot();

        let delta = GraphRowDelta::between(&before_snapshot, &after_snapshot).unwrap();
        let encoded = delta.to_msgpack().unwrap();
        assert_eq!(
            encoded,
            GraphRowDelta::between(&before_snapshot, &after_snapshot)
                .unwrap()
                .to_msgpack()
                .unwrap(),
            "row-delta digests must not depend on randomized hash iteration",
        );
        let decoded = GraphRowDelta::from_msgpack(&encoded).unwrap();
        let replay = GraphCore::from_snapshot(before_snapshot.clone(), 0).unwrap();
        decoded.apply_to(&replay).unwrap();
        let replayed = replay.snapshot();

        assert_eq!(canonical_nodes(&replayed), canonical_nodes(&after_snapshot));
        assert_eq!(edge_groups(&replayed), edge_groups(&after_snapshot));
        assert_eq!(replayed.schema_sources, after_snapshot.schema_sources);
        assert_eq!(
            replayed.semantic_store.embeddings_snapshot(),
            after_snapshot.semantic_store.embeddings_snapshot()
        );
        assert!(encoded.len() < after_snapshot.to_msgpack().unwrap().len());
    }

    // spec: MEDULLA-DECISION-ENGINE-R154.1
    #[test]
    fn delta_counts_a_changed_and_a_removed_memory_once() {
        let memory = |text: &str| props(serde_json::json!({"tenant_scope": "t", "text": text}));
        let before = GraphCore::new();
        before.add_node("memory:t:kept".into(), memory("a"));
        before.add_node("memory:t:gone".into(), memory("b"));
        let total = 2 * memory("a").len();
        let counter = props(serde_json::json!({"tenant_scope": "t", "bytes": total}));
        before.add_node("memory-quota:t".into(), counter);
        let staged = GraphCore::from_snapshot(before.snapshot(), 0).unwrap();
        staged.add_node("memory:t:kept".into(), memory("a longer text"));
        staged.remove_node("memory:t:gone".into());

        let delta = GraphRowDelta::between(&before.snapshot(), &staged.snapshot()).unwrap();
        let served = GraphCore::from_snapshot(before.snapshot(), 0).unwrap();
        delta.apply_to(&served).unwrap();
        let bytes = |core: &GraphCore| {
            let row = core.get_node_properties("memory-quota:t").unwrap();
            medulla_types::msgpack::decode_property_value(&row).unwrap()["bytes"].clone()
        };
        assert_eq!(bytes(&staged), memory("a longer text").len());
        assert_eq!(bytes(&served), bytes(&staged));
    }

    #[test]
    fn delta_replays_authoritative_schema_sources() {
        let before = GraphCore::new();
        let before_snapshot = before.snapshot();
        let after = GraphCore::from_snapshot(before_snapshot.clone(), 0).unwrap();
        install_operator(&after, "@prefix sh: <http://www.w3.org/ns/shacl#> .");
        let after_snapshot = after.snapshot();
        let delta = GraphRowDelta::between(&before_snapshot, &after_snapshot).unwrap();
        assert!(delta.schema_sources_update().is_some());
        let replay = GraphCore::from_snapshot(before_snapshot, 0).unwrap();
        delta.apply_to(&replay).unwrap();
        assert_eq!(replay.schema_sources(), after.schema_sources());
    }

    fn replay(before: &GraphSnapshot, after: &GraphSnapshot) -> GraphSnapshot {
        let delta = GraphRowDelta::between(before, after).unwrap();
        let replay = GraphCore::from_snapshot(before.clone(), 0).unwrap();
        delta.apply_to(&replay).unwrap();
        replay.snapshot()
    }

    fn assert_replayed(before: &GraphSnapshot, after: &GraphSnapshot) {
        let replayed = replay(before, after);
        assert_eq!(canonical_nodes(&replayed), canonical_nodes(after));
        assert_eq!(edge_groups(&replayed), edge_groups(after));
        assert_eq!(
            replayed.semantic_store.embeddings_snapshot(),
            after.semantic_store.embeddings_snapshot()
        );
    }

    #[test]
    fn delta_replays_embedding_removal_and_node_removal() {
        let before = GraphCore::new();
        for id in ["a", "b", "c"] {
            before.add_node(id.into(), props(serde_json::json!({ "id": id })));
        }
        before
            .add_edge("a".into(), "b".into(), props(serde_json::json!({"e": 1})))
            .unwrap();
        before
            .add_edge("b".into(), "c".into(), props(serde_json::json!({"e": 2})))
            .unwrap();
        before
            .semantic_store
            .write()
            .add_embedding("a".into(), vec![1.0, 0.0])
            .unwrap();
        let before_snapshot = before.snapshot();

        // Drop a's embedding while keeping the node (forced replacement that
        // must restore a->b), and remove c outright (its edge goes with it).
        let mut after_snapshot = before_snapshot.clone();
        after_snapshot.semantic_store = medulla_semantic_index::semantic::SemanticStore::new();
        after_snapshot.nodes.retain(|(id, _)| id != "c");
        after_snapshot.edges.retain(|(_, target, _)| target != "c");

        let delta = GraphRowDelta::between(&before_snapshot, &after_snapshot).unwrap();
        assert!(delta
            .operations()
            .iter()
            .any(|method| matches!(method, Method::RemoveNode { node_id } if node_id == "a")));
        assert!(!delta.preserves_node_derived_indexes());
        assert_replayed(&before_snapshot, &after_snapshot);
    }

    #[test]
    fn delta_between_identical_snapshots_is_empty() {
        let core = GraphCore::new();
        core.add_node("a".into(), props(serde_json::json!({"v": 1})));
        let snapshot = core.snapshot();
        let delta = GraphRowDelta::between(&snapshot, &snapshot).unwrap();
        assert!(delta.operations().is_empty());
        assert!(!delta.clears_ledger());
        assert!(delta.schema_sources_update().is_none());
        assert!(delta.preserves_node_derived_indexes());
    }

    #[test]
    fn delta_can_detach_the_final_dynamic_source() {
        let before = GraphCore::new();
        install_operator(&before, "@prefix sh: <http://www.w3.org/ns/shacl#> .");
        let before_snapshot = before.snapshot();
        let mut after_snapshot = before_snapshot.clone();
        after_snapshot.schema_sources =
            std::sync::Arc::new(medulla_graph_schema_sources::GraphSchemaSources::default());
        let delta = GraphRowDelta::between(&before_snapshot, &after_snapshot).unwrap();
        let replay = GraphCore::from_snapshot(before_snapshot, 0).unwrap();
        delta.apply_to(&replay).unwrap();
        assert!(replay.schema_sources().dynamic.is_empty());
    }

    /// MEDULLA-DURABLE-KERNEL-R064.8: a delta carries rows and no ledger entry; the graph that
    /// takes the rows writes the entries itself, and an emptied ledger is emptied there too.
    #[test]
    fn a_delta_carries_no_ledger_entry_and_still_empties_a_cleared_ledger() {
        let core = GraphCore::new();
        core.add_node("a".into(), props(serde_json::json!({"v": "only-once"})));
        let before = core.snapshot();
        core.add_node("b".into(), props(serde_json::json!({"v": "only-once"})));
        let after = core.snapshot();
        let delta = GraphRowDelta::between(&before, &after).unwrap();
        let encoded = delta.to_msgpack().unwrap();
        let entry = after.ledger.last().unwrap().as_bytes();
        assert!(!encoded.windows(entry.len()).any(|part| part == entry));
        assert_eq!(replay(&before, &after).ledger, after.ledger);

        core.clear_ledger();
        let cleared = core.snapshot();
        assert!(GraphRowDelta::between(&after, &cleared)
            .unwrap()
            .clears_ledger());
        assert!(replay(&after, &cleared).ledger.is_empty());
    }

    #[test]
    fn a_delta_of_another_version_is_refused() {
        let mut delta = delta_of(Vec::new());
        delta.schema_version = ROW_DELTA_VERSION - 1;
        let error = GraphRowDelta::from_msgpack(&delta.to_msgpack().unwrap()).unwrap_err();
        assert_eq!(error, "unsupported graph row-delta version");
    }

    fn delta_of(operations: Vec<Method>) -> GraphRowDelta {
        GraphRowDelta {
            schema_version: ROW_DELTA_VERSION,
            operations,
            replaces_existing_node: false,
            clears_ledger: false,
            schema_sources: None,
        }
    }

    #[test]
    fn apply_refuses_missing_endpoints_and_non_row_operations() {
        let core = GraphCore::new();
        core.add_node("a".into(), props(serde_json::json!({})));
        core.add_node("gone".into(), props(serde_json::json!({})));
        let add_edge = |target: &str| Method::AddEdge {
            source_id: "a".to_string(),
            target_id: target.to_string(),
            properties_msgpack: props(serde_json::json!({})),
        };
        let missing = "graph row delta edge has a missing final endpoint";
        assert_eq!(
            delta_of(vec![add_edge("absent")])
                .apply_to(&core)
                .unwrap_err(),
            missing
        );
        let removed_endpoint = delta_of(vec![
            Method::RemoveNode {
                node_id: "gone".to_string(),
            },
            add_edge("gone"),
        ]);
        assert_eq!(removed_endpoint.apply_to(&core).unwrap_err(), missing);
        assert_eq!(core.node_count(), 2, "a refused delta applies nothing");
        let readded_endpoint = delta_of(vec![
            Method::AddNode {
                node_id: "new".to_string(),
                properties_msgpack: props(serde_json::json!({})),
            },
            add_edge("new"),
        ]);
        readded_endpoint.apply_to(&core).unwrap();
        assert_eq!(core.node_count(), 3);

        let non_row = delta_of(vec![Method::ClearGraph]);
        assert!(non_row.validate().is_err());
        assert_eq!(
            non_row.apply_to(&core).unwrap_err(),
            "graph row delta contains a non-projectable operation"
        );
    }

    fn canonical_nodes(snapshot: &GraphSnapshot) -> BTreeMap<String, Vec<u8>> {
        snapshot
            .nodes
            .iter()
            .map(|(id, properties)| (id.clone(), properties.as_ref().clone()))
            .collect()
    }

    fn digest_of(parts: &[&[u8]]) -> String {
        let mut digest = SegmentDigest::new();
        for part in parts {
            digest.push(part).unwrap();
        }
        digest.finish()
    }

    // spec: MEDULLA-DURABLE-KERNEL-R879.1
    #[test]
    fn the_segmented_digest_is_the_sha256_of_the_segments_in_order() {
        use sha2::Digest;
        let ordered = digest_of(&[b"alpha", b"beta"]);
        assert_eq!(ordered, hex::encode(sha2::Sha256::digest(b"alphabeta")));
        assert_ne!(ordered, digest_of(&[b"beta", b"alpha"]));

        let too_big =
            vec![0u8; medulla_mutation_types::mutation_scope::MAX_MUTATION_WRITE_BYTES + 1];
        assert!(SegmentDigest::new().push(&too_big).is_err());
    }
}
