//! Branch diff and time-travel reads (MEDULLA-BRANCH-MERGE-R006).
//!
//! A branch has ONE commit chain (R002) and every commit carries the record
//! that produced it as its payload: a branch write's mutation, or a source
//! changeset (MEDULLA-SCM-R002). The state of the branch at any version on
//! the chain is therefore the fold of the payloads up to that commit, and the
//! diff between two versions is the changes of the commits between them:
//!
//! - `BranchReadAt` folds the chain up to the commit whose `engine_version`
//!   is asked for and answers the nodes and edges at that point. A version no
//!   commit produced refuses `BRANCH_VERSION_NOT_ON_CHAIN`. Two commits at
//!   one version resolve to the newest.
//! - `BranchDiff` lists, per commit after `from_version` up to `to_version`,
//!   each entity change as added, updated or deleted against the state before
//!   it, bounded by the `branch.diff_page_size` knob.
//!
//! Both resolve the branch through [`super::resolve_target`], so a foreign
//! tenant refuses `BRANCH_TENANT_DENIED` before any chain read. Writes: none.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use medulla_graph_core::graph::{blob_relation_type, GraphCore};
use medulla_graph_core::row_markings::{relation_only, withheld_by_markings};
use medulla_mutation_types::branch::{BranchCommit, BranchRef, MergeChange, MergePublication};
use medulla_mutation_types::versioning::{
    page_of, BranchSnapshot, DiffEntity, DiffOperation, KgDiff, KgDiffEntry, KgTransaction,
    SnapshotEdge, SnapshotNode,
};
use medulla_protocol_types::protocol::Method;
use medulla_protocol_types_result_contract::support_04::{Response, ResultPayload};
use medulla_server_api::state::ServerState;
use medulla_server_api_knob_config::authority_context::VerifiedRequestContext;
use medulla_server_api_knob_config::carrier::GraphReadAuthority;
use medulla_server_api_knob_config::row_sight::RowSight;
use medulla_source_types::source_changeset::{Changeset, PathOp};
use medulla_types_contract::contract::ServerErrorCode;
use tokio::sync::RwLock;

/// The wire fields of `Method::BranchDiff`.
#[derive(Debug, Clone)]
pub struct BranchDiffRequest {
    pub tenant: String,
    pub graph: String,
    pub branch: String,
    pub from_version: Option<u64>,
    pub to_version: Option<u64>,
    pub offset: u64,
}

/// The wire fields of `Method::BranchReadAt`.
#[derive(Debug, Clone)]
pub struct BranchReadAtRequest {
    pub tenant: String,
    pub graph: String,
    pub branch: String,
    pub engine_version: u64,
}

use super::basis::{same_edge, Place};
use super::merge::{EntityIdentity, EntitySnapshot, EntityVersion};

/// One chain commit with the payload it carries, oldest first.
pub type ChainEntry = (BranchCommit, Option<Vec<u8>>);

/// Source, target and relation of an edge.
type EdgeKey = (String, String, String);

/// The operations that leave exactly this edge of its relation between its two nodes. They
/// touch no other relation, and applying them twice leaves the same state.
fn write_edge(
    (source, target, relation): &EdgeKey,
    properties: serde_json::Value,
) -> [serde_json::Value; 2] {
    [
        remove_relation(source, target, relation),
        serde_json::json!({
            "op": "add_edge", "source": source, "target": target, "properties": properties
        }),
    ]
}

fn remove_relation(source: &str, target: &str, relation: &str) -> serde_json::Value {
    serde_json::json!({
        "op": "remove_edge", "source": source, "target": target, "relationship": relation
    })
}

/// The nodes and edges of a branch at one point of its chain.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct VersionState {
    nodes: BTreeMap<String, Vec<u8>>,
    /// The edges by source, target and relation: two nodes can have one of each relation.
    edges: BTreeMap<EdgeKey, Vec<u8>>,
    /// Nodes a folded payload removed, kept even when the fold never held them: a branch that
    /// removes a node of the graph it was cut from has no row for it, and a merge into the base
    /// graph must still remove it (MEDULLA-BRANCH-MERGE-R007).
    removed_nodes: BTreeSet<String>,
    /// Pairs whose edges a folded payload removed, kept for the same reason as `removed_nodes`,
    /// also when the branch wrote an edge between the two again.
    removed_edges: BTreeSet<(String, String)>,
    /// Edges that a folded payload replaced by one of another relation between the same nodes.
    replaced_edges: BTreeSet<EdgeKey>,
    /// What the branch says of the nodes it wrote a part of without holding their row: a branch
    /// starts empty, so an upsert or a create over a node of the graph it was cut from leaves
    /// that row out. A merge into the base graph lays the part over the row
    /// (MEDULLA-FEDERATED-QUERY-R752.6).
    parts: BTreeMap<String, Vec<u8>>,
    /// The payload methods that changed the branch and cannot be folded into rows. A merge
    /// refuses `BRANCH_PAYLOAD_UNREPLAYABLE` naming them; a read lists them as `other` changes.
    unreplayable: BTreeSet<String>,
}

fn change(entity: DiffEntity, operation: DiffOperation, image_ref: &str) -> KgDiffEntry {
    KgDiffEntry {
        entity,
        operation,
        image_ref: image_ref.to_string(),
    }
}

fn other(method: &str, image_ref: &str) -> Vec<KgDiffEntry> {
    vec![change(
        DiffEntity::Other {
            method: method.to_string(),
        },
        DiffOperation::Updated,
        image_ref,
    )]
}

/// The MessagePack of an object without properties.
const NO_PROPERTIES: &[u8] = b"\x80";

impl VersionState {
    fn upsert_node(&mut self, id: &str, props: &[u8], image_ref: &str) -> KgDiffEntry {
        self.removed_nodes.remove(id);
        self.parts.remove(id);
        let operation = if self.nodes.insert(id.to_string(), props.to_vec()).is_some() {
            DiffOperation::Updated
        } else {
            DiffOperation::Added
        };
        change(
            DiffEntity::Node { id: id.to_string() },
            operation,
            image_ref,
        )
    }

    /// Whether the fold does not know the whole row of the node `id`: it never held it, or holds
    /// a part. A node that the branch removed has no row any more.
    fn lacks_the_row(&self, id: &str) -> bool {
        self.parts.contains_key(id)
            || !(self.nodes.contains_key(id) || self.removed_nodes.contains(id))
    }

    /// [`Self::upsert_node`], with the `part` of the row that the branch says, if it lacks the row.
    fn write_part(
        &mut self,
        id: &str,
        props: &[u8],
        part: Option<Vec<u8>>,
        image_ref: &str,
    ) -> KgDiffEntry {
        let entry = self.upsert_node(id, props, image_ref);
        if let Some(part) = part {
            self.parts.insert(id.to_string(), part);
        }
        entry
    }

    /// The part of the row of the node `id` that this state says, if it lacks the row.
    pub fn part_of(&self, id: &str) -> Option<&[u8]> {
        self.parts.get(id).map(Vec::as_slice)
    }

    /// Lay every part over the row that `base`, the graph the branch was cut from, holds.
    pub fn complete_over(&mut self, base: &BTreeMap<String, Vec<u8>>) -> Result<(), String> {
        for (id, part) in std::mem::take(&mut self.parts) {
            if let Some(row) = base.get(&id) {
                let whole =
                    medulla_graph_algos::algorithms::merge_batch_node_properties(row, &part)?;
                self.nodes.insert(id, whole);
            }
        }
        Ok(())
    }

    fn upsert_edge(
        &mut self,
        source: &str,
        target: &str,
        props: &[u8],
        image_ref: &str,
    ) -> KgDiffEntry {
        let relation = blob_relation_type(props);
        let key = (source.to_string(), target.to_string(), relation);
        let operation = if self.edges.insert(key, props.to_vec()).is_some() {
            DiffOperation::Updated
        } else {
            DiffOperation::Added
        };
        let entity = DiffEntity::Edge {
            source: source.to_string(),
            target: target.to_string(),
        };
        change(entity, operation, image_ref)
    }

    fn remove_node(&mut self, id: &str, image_ref: &str) -> Vec<KgDiffEntry> {
        self.removed_nodes.insert(id.to_string());
        self.parts.remove(id);
        if self.nodes.remove(id).is_none() {
            return Vec::new();
        }
        // A removed node takes its incident edges with it.
        let incident: BTreeSet<(String, String)> = self
            .edges
            .keys()
            .filter(|(source, target, _)| source == id || target == id)
            .map(|(source, target, _)| (source.clone(), target.clone()))
            .collect();
        let mut entries = vec![change(
            DiffEntity::Node { id: id.to_string() },
            DiffOperation::Deleted,
            image_ref,
        )];
        for (source, target) in incident {
            self.remove_edge_rows(&source, &target);
            entries.push(change(
                DiffEntity::Edge { source, target },
                DiffOperation::Deleted,
                image_ref,
            ));
        }
        entries
    }

    /// Remove every edge from `source` to `target`, and say whether the fold held one.
    fn remove_edge_rows(&mut self, source: &str, target: &str) -> bool {
        self.removed_edges
            .insert((source.to_string(), target.to_string()));
        let held = self.edges.len();
        self.edges
            .retain(|(from, to, _), _| from != source || to != target);
        self.edges.len() < held
    }

    /// Remove the edge of `relation` from `source` to `target`, if the fold holds it.
    fn remove_edge_relation(&mut self, source: &str, target: &str, relation: &str) -> bool {
        let key = (source.to_string(), target.to_string(), relation.to_string());
        self.replaced_edges.insert(key.clone());
        self.edges.remove(&key).is_some()
    }

    /// The edges from `source` to `target`.
    fn edges_between<'a>(
        &'a self,
        source: &'a str,
        target: &'a str,
    ) -> impl Iterator<Item = (&'a EdgeKey, &'a Vec<u8>)> {
        let first = (source.to_string(), target.to_string(), String::new());
        self.edges
            .range(first..)
            .take_while(move |((from, to, _), _)| from == source && to == target)
    }

    /// The places whose edges the folded commits changed (MEDULLA-BRANCH-MERGE-R012).
    pub(super) fn edge_places(&self) -> BTreeSet<Place> {
        let written = self
            .edges
            .keys()
            .chain(&self.replaced_edges)
            .map(|(source, target, _)| (source, target));
        let pairs = written
            .chain(self.removed_edges.iter().map(|(from, to)| (from, to)))
            .map(|(source, target)| Place::Pair(source.clone(), target.clone()));
        let gone = |id: &&String| !self.nodes.contains_key(*id);
        let removed = self.removed_nodes.iter().filter(gone).cloned();
        pairs.chain(removed.map(Place::Node)).collect()
    }

    /// Whether `main` holds at `place` what these commits leave there. A relation they say
    /// nothing of counts only when they removed every edge of the pair.
    pub(super) fn is_held_at(&self, place: &Place, main: &GraphCore) -> bool {
        match place {
            Place::Node(id) if !self.nodes.contains_key(id) => !main.has_node(id),
            Place::Node(id) => {
                let held = main.incident_pairs(id);
                let own = self
                    .edges
                    .keys()
                    .filter(|(source, target, _)| source == id || target == id)
                    .map(|(source, target, _)| (source.clone(), target.clone()));
                let pairs: BTreeSet<_> = own.chain(held).collect();
                pairs
                    .iter()
                    .all(|(source, target)| self.is_all_of(source, target, main))
            }
            Place::Pair(source, target)
                if self
                    .removed_edges
                    .contains(&(source.clone(), target.clone())) =>
            {
                self.is_all_of(source, target, main)
            }
            Place::Pair(source, target) => {
                let held = main.get_edge_properties(source, target);
                let relation = |image: &Vec<u8>| blob_relation_type(image);
                self.edges_between(source, target)
                    .all(|((_, _, name), own)| {
                        let mut same = held.iter().filter(|image| relation(image) == *name);
                        same.next().is_some_and(|image| same_edge(image, own))
                            && same.next().is_none()
                    })
                    && !held.iter().any(|image| {
                        let key = (source.clone(), target.clone(), relation(image));
                        self.replaced_edges.contains(&key) && !self.edges.contains_key(&key)
                    })
            }
        }
    }

    /// Whether the edges of the fold from `source` to `target` are all that `main` holds there.
    fn is_all_of(&self, source: &str, target: &str, main: &GraphCore) -> bool {
        let held = main.get_edge_properties(source, target);
        let own: Vec<_> = self.edges_between(source, target).collect();
        held.len() == own.len()
            && own
                .iter()
                .all(|(_, own)| held.iter().any(|image| same_edge(image, own)))
    }

    /// Fold one `BatchUpdate` payload: each operation is the row change the graph applies.
    /// An embedding operation has no row in the fold, so it cannot be replayed.
    fn apply_batch(&mut self, operations_msgpack: &[u8], image_ref: &str) -> Vec<KgDiffEntry> {
        use medulla_graph_algos::algorithms::{decode_batch_operations, BatchOperation};
        let Ok(operations) = decode_batch_operations(operations_msgpack) else {
            self.unreplayable.insert("BatchUpdate".to_string());
            return other("BatchUpdate", image_ref);
        };
        let mut entries = Vec::new();
        for operation in operations {
            match operation {
                BatchOperation::AddNode {
                    id,
                    properties_msgpack,
                    upsert,
                } => {
                    let over = |current: Option<&Vec<u8>>| {
                        current
                            .and_then(|current| {
                                medulla_graph_algos::algorithms::merge_batch_node_properties(
                                    current,
                                    &properties_msgpack,
                                )
                                .ok()
                            })
                            .unwrap_or_else(|| properties_msgpack.clone())
                    };
                    let part =
                        (upsert && self.lacks_the_row(&id)).then(|| over(self.parts.get(&id)));
                    let row = if upsert {
                        over(self.nodes.get(&id))
                    } else {
                        properties_msgpack.clone()
                    };
                    entries.push(self.write_part(&id, &row, part, image_ref));
                }
                BatchOperation::RemoveNode { id } => {
                    entries.extend(self.remove_node(&id, image_ref))
                }
                BatchOperation::AddEdge {
                    source,
                    target,
                    properties_msgpack,
                    ..
                } => {
                    entries.push(self.upsert_edge(&source, &target, &properties_msgpack, image_ref))
                }
                // The fold keeps one row per pair, so it cannot replay a type-scoped removal.
                BatchOperation::RemoveEdge {
                    relationship: Some(_),
                    ..
                } => {
                    self.unreplayable
                        .insert("BatchUpdate.remove_edge_typed".to_string());
                    entries.extend(other("BatchUpdate.remove_edge_typed", image_ref));
                }
                BatchOperation::RemoveEdge {
                    source,
                    target,
                    relationship: None,
                } => {
                    if self.remove_edge_rows(&source, &target) {
                        entries.push(change(
                            DiffEntity::Edge { source, target },
                            DiffOperation::Deleted,
                            image_ref,
                        ));
                    }
                }
                BatchOperation::AddEmbedding { .. } => {
                    self.unreplayable
                        .insert("BatchUpdate.add_embedding".to_string());
                    entries.extend(other("BatchUpdate.add_embedding", image_ref));
                }
                BatchOperation::DeclareEmbeddingSpace { .. } => {
                    self.unreplayable
                        .insert("BatchUpdate.declare_embedding_space".to_string());
                    entries.extend(other("BatchUpdate.declare_embedding_space", image_ref));
                }
            }
        }
        entries
    }

    /// The payload methods of this state's commits that a merge cannot replay.
    pub fn unreplayable(&self) -> &BTreeSet<String> {
        &self.unreplayable
    }

    pub(super) fn apply_mutation(
        &mut self,
        mutation: &Method,
        image_ref: &str,
    ) -> Vec<KgDiffEntry> {
        match mutation {
            Method::BatchUpdate { operations_msgpack } => {
                self.apply_batch(operations_msgpack, image_ref)
            }
            Method::AddNode {
                node_id,
                properties_msgpack,
            } => vec![self.upsert_node(node_id, properties_msgpack, image_ref)],
            // An existing node is never overwritten: no change.
            Method::CreateNodeIfAbsent {
                node_id,
                properties_msgpack,
            } => {
                if self.nodes.contains_key(node_id) {
                    Vec::new()
                } else {
                    // Over a node of the base graph the create says nothing.
                    let part = self.lacks_the_row(node_id).then(|| NO_PROPERTIES.to_vec());
                    vec![self.write_part(node_id, properties_msgpack, part, image_ref)]
                }
            }
            Method::RemoveNode { node_id } => self.remove_node(node_id, image_ref),
            Method::AddEdge {
                source_id,
                target_id,
                properties_msgpack,
            } => vec![self.upsert_edge(source_id, target_id, properties_msgpack, image_ref)],
            Method::SupersedeEdge {
                source_id,
                target_id,
                properties_msgpack,
                prior_source,
                prior_target,
                prior_relationship,
                ..
            } => {
                if (prior_source, prior_target) == (source_id, target_id) {
                    let prior = (
                        source_id.clone(),
                        target_id.clone(),
                        prior_relationship.clone(),
                    );
                    self.edges.remove(&prior);
                    self.replaced_edges.insert(prior);
                }
                vec![self.upsert_edge(source_id, target_id, properties_msgpack, image_ref)]
            }
            Method::RemoveEdge {
                relationship: Some(_),
                ..
            } => {
                self.unreplayable.insert("RemoveEdge.typed".to_string());
                other("RemoveEdge.typed", image_ref)
            }
            Method::RemoveEdge {
                source_id,
                target_id,
                relationship: None,
            } => match self.remove_edge_rows(source_id, target_id) {
                true => vec![change(
                    DiffEntity::Edge {
                        source: source_id.clone(),
                        target: target_id.clone(),
                    },
                    DiffOperation::Deleted,
                    image_ref,
                )],
                false => Vec::new(),
            },
            // Closes the windows of an edge; the edge stays, changed. The close time is not in
            // the row bytes the fold keeps, so a merge cannot replay it.
            Method::InvalidateEdge {
                source_id,
                target_id,
                ..
            } => {
                self.unreplayable.insert("InvalidateEdge".to_string());
                if self.edges_between(source_id, target_id).next().is_some() {
                    vec![change(
                        DiffEntity::Edge {
                            source: source_id.clone(),
                            target: target_id.clone(),
                        },
                        DiffOperation::Updated,
                        image_ref,
                    )]
                } else {
                    Vec::new()
                }
            }
            // A mutation this feed does not enumerate is named, never hidden, and a merge
            // refuses it rather than publish a state that left its effect out.
            _ => {
                let name = method_name(mutation);
                self.unreplayable.insert(name.clone());
                other(&name, image_ref)
            }
        }
    }

    /// Fold one merge publication: its explicit changes onto the target state
    /// (MEDULLA-BRANCH-MERGE-R007).
    pub(super) fn apply_merge(
        &mut self,
        merge: &MergePublication,
        image_ref: &str,
    ) -> Vec<KgDiffEntry> {
        let mut entries = Vec::new();
        for item in &merge.changes {
            match item {
                MergeChange::Node {
                    id,
                    properties_msgpack: Some(props),
                    part_msgpack,
                } => entries.push(self.write_part(id, props, part_msgpack.clone(), image_ref)),
                MergeChange::Node {
                    id,
                    properties_msgpack: None,
                    ..
                } => entries.extend(self.remove_node(id, image_ref)),
                MergeChange::Edge {
                    source,
                    target,
                    properties_msgpack: Some(props),
                    ..
                } => entries.push(self.upsert_edge(source, target, props, image_ref)),
                MergeChange::Edge {
                    source,
                    target,
                    relation_type,
                    properties_msgpack: None,
                } => {
                    if self.remove_edge_relation(source, target, relation_type) {
                        entries.push(change(
                            DiffEntity::Edge {
                                source: source.clone(),
                                target: target.clone(),
                            },
                            DiffOperation::Deleted,
                            image_ref,
                        ));
                    }
                }
            }
        }
        entries
    }

    /// The `BatchUpdate` operations that turn `self` into `next`
    /// (MEDULLA-BRANCH-MERGE-R007): removed edges, removed nodes, then every
    /// node and edge that is new or changed, nodes before edges. A changed node is written with
    /// `add_node`, which replaces the row outright, so a property the merged state dropped is
    /// removed from the target graph (`upsert_node` would merge over the old row and keep it).
    /// An edge replaces the one of its relation and leaves the others. The target data graph
    /// applies them through the ordinary mutation compile path, so a read of it after a merge
    /// sees exactly the folded state, and applying them twice leaves the same state.
    pub fn operations_to(&self, next: &VersionState) -> Result<Vec<serde_json::Value>, String> {
        let properties = |bytes: &[u8]| -> Result<serde_json::Value, String> {
            if bytes.is_empty() {
                return Ok(serde_json::json!({}));
            }
            let decoded: BTreeMap<String, serde_json::Value> = rmp_serde::from_slice(bytes)
                .map_err(|error| format!("undecodable properties: {error}"))?;
            Ok(serde_json::Value::Object(decoded.into_iter().collect()))
        };
        let mut operations = Vec::new();
        for (source, target, relation) in self
            .edges
            .keys()
            .filter(|key| !next.edges.contains_key(*key))
        {
            if next.nodes.contains_key(source) && next.nodes.contains_key(target) {
                operations.push(remove_relation(source, target, relation));
            }
        }
        for id in self.nodes.keys().filter(|id| !next.nodes.contains_key(*id)) {
            operations.push(serde_json::json!({"op": "remove_node", "id": id}));
        }
        for (id, bytes) in &next.nodes {
            if self.nodes.get(id) != Some(bytes) {
                operations.push(serde_json::json!({
                    "op": "add_node", "id": id, "properties": properties(bytes)?
                }));
            }
        }
        for (key, bytes) in &next.edges {
            if self.edges.get(key) != Some(bytes) {
                operations.extend(write_edge(key, properties(bytes)?));
            }
        }
        Ok(operations)
    }

    /// The `BatchUpdate` operations that apply this state's net changes to a graph that holds
    /// other data: every removal the folded commits made, then every row they leave, nodes before
    /// edges (MEDULLA-BRANCH-MERGE-R007, a merge into the base graph). Applying them twice leaves
    /// the same state.
    pub fn trunk_operations(&self) -> Result<Vec<serde_json::Value>, String> {
        let mut operations = Vec::new();
        for (source, target) in &self.removed_edges {
            operations
                .push(serde_json::json!({"op": "remove_edge", "source": source, "target": target}));
        }
        for (source, target, relation) in &self.replaced_edges {
            operations.push(remove_relation(source, target, relation));
        }
        for id in &self.removed_nodes {
            if !self.nodes.contains_key(id) {
                operations.push(serde_json::json!({"op": "remove_node", "id": id}));
            }
        }
        operations.extend(VersionState::default().operations_to(self)?);
        Ok(operations)
    }

    /// A state holding only the given node rows: the base graph's nodes at one version, or its
    /// current nodes, read for the ids a branch touched (MEDULLA-BRANCH-MERGE-R007, a merge into
    /// the base graph).
    pub fn from_node_rows(nodes: BTreeMap<String, Vec<u8>>) -> Self {
        Self {
            nodes,
            ..Self::default()
        }
    }

    /// The node ids the folded commits wrote or removed.
    pub fn touched_nodes(&self) -> BTreeSet<String> {
        self.nodes
            .keys()
            .chain(self.removed_nodes.iter())
            .cloned()
            .collect()
    }

    /// The raw property bytes of the node `id`, if it is present.
    pub fn node_properties(&self, id: &str) -> Option<&[u8]> {
        self.nodes.get(id).map(Vec::as_slice)
    }

    /// The raw property bytes of the edge of `relation` from `source` to `target`, if present.
    pub fn edge_properties(&self, source: &str, target: &str, relation: &str) -> Option<&[u8]> {
        self.edges
            .get(&(source.to_string(), target.to_string(), relation.to_string()))
            .map(Vec::as_slice)
    }

    /// The state as merge entities (MEDULLA-BRANCH-MERGE-R004): a node is
    /// `(tenant, type, key)` with `type` read from its `type` or `node_type`
    /// property and `key` its node id; an edge is `(source, target,
    /// relation_type)` with the relation that the graph gives the stored edge
    /// (MEDULLA-REPO-INGEST-R009.1).
    pub fn entities(&self, tenant: &str) -> Result<EntitySnapshot, String> {
        let mut snapshot = EntitySnapshot::new();
        for (id, bytes) in &self.nodes {
            let properties = properties_text(bytes)?;
            let node_type = ["type", "node_type"]
                .iter()
                .find_map(|key| properties.get(*key))
                .cloned()
                .unwrap_or_default();
            snapshot.insert(
                EntityIdentity::Node {
                    tenant: tenant.to_string(),
                    node_type,
                    key: id.clone(),
                },
                EntityVersion { properties },
            );
        }
        for ((source, target, relation), bytes) in &self.edges {
            let properties = properties_text(bytes)?;
            snapshot.insert(
                EntityIdentity::Edge {
                    source: source.clone(),
                    target: target.clone(),
                    relation_type: relation.clone(),
                },
                EntityVersion { properties },
            );
        }
        Ok(snapshot)
    }

    /// Fold one commit payload into the state, returning its changes in apply
    /// order. A source changeset lists its paths; a commit with no readable
    /// payload is named, so no commit is silently empty.
    pub fn apply_payload(&mut self, payload: Option<&[u8]>, image_ref: &str) -> Vec<KgDiffEntry> {
        let Some(bytes) = payload else {
            self.unreplayable.insert("unrecorded".to_string());
            return other("unrecorded", image_ref);
        };
        if let Ok(merge) = rmp_serde::from_slice::<MergePublication>(bytes) {
            return self.apply_merge(&merge, image_ref);
        }
        if let Ok(mutation) = rmp_serde::from_slice::<Method>(bytes) {
            return self.apply_mutation(&mutation, image_ref);
        }
        if let Ok(changeset) = rmp_serde::from_slice::<Changeset>(bytes) {
            return changeset
                .changed_paths
                .iter()
                .map(|entry| {
                    let operation = match entry.op {
                        PathOp::Add | PathOp::Rename => DiffOperation::Added,
                        PathOp::Modify => DiffOperation::Updated,
                        PathOp::Delete => DiffOperation::Deleted,
                    };
                    change(
                        DiffEntity::Path {
                            path: entry.path.clone(),
                        },
                        operation,
                        image_ref,
                    )
                })
                .collect();
        }
        self.unreplayable.insert("undecodable".to_string());
        other("undecodable", image_ref)
    }

    /// Leave out the nodes the reader does not see, put the notice in place of the content it
    /// may not read, and keep of the edges of such a node only the relation.
    fn withhold(&mut self, writers: &Writers, sight: &dyn ImageSight) {
        let mut withheld = BTreeSet::new();
        self.nodes.retain(|id, image| {
            match sight.of(id, Some(image), writers.get(id).map(String::as_str)) {
                RowSight::Full => true,
                RowSight::IdOnly(reason) => {
                    *image = reason.notice();
                    withheld.insert(id.clone());
                    true
                }
                RowSight::Hidden => false,
            }
        });
        let nodes = &self.nodes;
        self.edges.retain(|(source, target, _), image| {
            let mut bare = false;
            for end in [source, target] {
                if nodes.contains_key(end) {
                    bare |= withheld.contains(end);
                    continue;
                }
                // An end the chain holds no row of is one of the base graph.
                match sight.of(end, None, None) {
                    RowSight::Full => {}
                    RowSight::IdOnly(_) => bare = true,
                    RowSight::Hidden => return false,
                }
            }
            if bare {
                *image = relation_only(image);
            }
            true
        });
    }

    fn snapshot(&self, branch: &str, commit: &BranchCommit) -> BranchSnapshot {
        BranchSnapshot {
            branch: branch.to_string(),
            engine_version: commit.engine_version,
            commit: commit.clone(),
            nodes: self
                .nodes
                .iter()
                .map(|(id, props)| SnapshotNode {
                    id: id.clone(),
                    properties_msgpack: props.clone(),
                })
                .collect(),
            edges: self
                .edges
                .iter()
                .map(|((source, target, _), props)| SnapshotEdge {
                    source: source.clone(),
                    target: target.clone(),
                    properties_msgpack: props.clone(),
                })
                .collect(),
        }
    }
}

/// Decode a property blob into text values: a string stays as it is, any other
/// value is its JSON text. An empty blob has no properties.
pub(super) fn properties_text(bytes: &[u8]) -> Result<BTreeMap<String, String>, String> {
    if bytes.is_empty() {
        return Ok(BTreeMap::new());
    }
    let decoded: BTreeMap<String, serde_json::Value> =
        rmp_serde::from_slice(bytes).map_err(|error| format!("undecodable properties: {error}"))?;
    Ok(decoded
        .into_iter()
        .map(|(key, value)| match value {
            serde_json::Value::String(text) => (key, text),
            other => (key, other.to_string()),
        })
        .collect())
}

/// The state after folding every commit of a first-parent chain, oldest first.
pub fn fold_chain(chain: &[ChainEntry]) -> VersionState {
    let mut state = VersionState::default();
    for (commit, payload) in chain {
        state.apply_payload(payload.as_deref(), &image_ref(commit));
    }
    state
}

/// The state at the commit `commit_id` of a first-parent chain, or `None` when
/// that commit is not on this chain.
pub fn fold_to_commit(chain: &[ChainEntry], commit_id: &str) -> Option<VersionState> {
    let end = chain
        .iter()
        .position(|(commit, _)| commit.id == commit_id)?;
    Some(fold_chain(&chain[..=end]))
}

/// The method's variant name: the leading identifier of its `Debug` form.
fn method_name(method: &Method) -> String {
    format!("{method:?}")
        .chars()
        .take_while(|c| c.is_ascii_alphanumeric() || *c == '_')
        .collect()
}

/// The image ref of a commit's changes.
fn image_ref(commit: &BranchCommit) -> String {
    format!("commit:{}", commit.id)
}

/// The index of the newest chain commit produced at `engine_version`.
fn index_of_version(chain: &[ChainEntry], engine_version: u64) -> Option<usize> {
    chain
        .iter()
        .rposition(|(commit, _)| commit.engine_version == engine_version)
}

/// The principal that wrote the newest image of each node.
type Writers = BTreeMap<String, String>;

fn note_writers(writers: &mut Writers, changes: &[KgDiffEntry], actor: &str) {
    for change in changes {
        if let (DiffEntity::Node { id }, DiffOperation::Added | DiffOperation::Updated) =
            (&change.entity, change.operation)
        {
            writers.insert(id.clone(), actor.to_string());
        }
    }
}

/// What a reader sees of one image of a node on a chain (MEDULLA-IDENTITY-R944).
pub trait ImageSight {
    /// `image` is `None` for a node the chain holds no row of, `writer` the principal that
    /// wrote the image.
    fn of(&self, id: &str, image: Option<&[u8]>, writer: Option<&str>) -> RowSight;
}

/// The sight of one verified request: the row as it stands now, on the branch and in its base
/// graph, and the image each have a say, and the stricter one decides.
struct RequestSight<'a> {
    authority: GraphReadAuthority,
    principal: &'a str,
    graphs: Vec<Arc<medulla_graph_core::graph::GraphCore>>,
}

impl ImageSight for RequestSight<'_> {
    fn of(&self, id: &str, image: Option<&[u8]>, writer: Option<&str>) -> RowSight {
        let mut withheld = None;
        let mut stands = false;
        for core in &self.graphs {
            let Some(row) = core.get_node_properties(id) else {
                continue;
            };
            stands = true;
            match self.authority.row_sight(core, id, &row) {
                RowSight::Hidden => return RowSight::Hidden,
                RowSight::IdOnly(reason) => withheld = Some(reason),
                RowSight::Full => {}
            }
        }
        // A commit keeps the write as it was sent, before the row got its owner. Of a row that
        // is gone only the image and its writer are left.
        if !stands && writer != Some(self.principal) {
            return RowSight::Hidden;
        }
        withheld
            .or_else(|| withheld_by_markings(image?, &self.authority.held_markings()))
            .map_or(RowSight::Full, RowSight::IdOnly)
    }
}

/// Take the content out of every conflict of a merge `receipt` that concerns a row the request
/// may not read. The stored commit keeps the complete record.
pub async fn withhold_conflicts(
    state: &Arc<RwLock<ServerState>>,
    verified: &VerifiedRequestContext,
    names: [&str; 2],
    receipt: &mut medulla_mutation_types::branch::BranchMergeReceipt,
) -> Result<(), String> {
    if receipt.conflicts.is_empty() {
        return Ok(());
    }
    let sight = request_sight(state, verified, names).await?;
    let held = sight.authority.held_markings();
    for conflict in &mut receipt.conflicts {
        let marked = [&conflict.candidate_a, &conflict.candidate_b]
            .into_iter()
            .any(|candidate| withheld_candidate(candidate, &held));
        if marked || names_an_unreadable_row(&conflict.entity, &sight) {
            for candidate in [&mut conflict.candidate_a, &mut conflict.candidate_b] {
                if !candidate.is_empty() {
                    *candidate = BTreeMap::from([(
                        medulla_graph_core::rls::REDACTED_KEY.to_string(),
                        "true".to_string(),
                    )]);
                }
            }
        }
    }
    Ok(())
}

/// Whether the markings among the property texts of one side of a conflict withhold it.
fn withheld_candidate(candidate: &BTreeMap<String, String>, held: &BTreeSet<String>) -> bool {
    let Some(text) = candidate.get(medulla_graph_core::rls::MARKINGS_KEY) else {
        return false;
    };
    // The value is the JSON text of the stored list; any other text is one no request reads.
    let markings: serde_json::Value =
        serde_json::from_str(text).unwrap_or_else(|_| serde_json::Value::String(text.clone()));
    let row = serde_json::json!({ (medulla_graph_core::rls::MARKINGS_KEY): markings });
    rmp_serde::to_vec_named(&row).map_or(true, |blob| withheld_by_markings(&blob, held).is_some())
}

/// The most comma-separated parts of a conflict entity that are looked up.
const ENTITY_PARTS_MAX: usize = 64;

/// Whether `entity`, `node(tenant,type,id)` or `edge(source,target,relation)`, names a row the
/// request may not read. An id may hold a comma, so every run of its parts is looked up; an
/// entity of more parts than [`ENTITY_PARTS_MAX`] counts as unreadable.
fn names_an_unreadable_row(entity: &str, sight: &RequestSight<'_>) -> bool {
    let inner = entity
        .split_once('(')
        .and_then(|(_, rest)| rest.strip_suffix(')'))
        .unwrap_or(entity);
    let parts: Vec<&str> = inner.split(',').take(ENTITY_PARTS_MAX + 1).collect();
    if parts.len() > ENTITY_PARTS_MAX {
        return true;
    }
    (0..parts.len()).any(|start| {
        (start + 1..=parts.len()).any(|end| {
            let id = parts[start..end].join(",");
            sight.graphs.iter().any(|core| {
                core.get_node_properties(&id)
                    .is_some_and(|row| sight.authority.row_sight(core, &id, &row) != RowSight::Full)
            })
        })
    })
}

async fn request_sight<'a>(
    state: &Arc<RwLock<ServerState>>,
    verified: &'a VerifiedRequestContext,
    names: [&str; 2],
) -> Result<RequestSight<'a>, String> {
    let open =
        medulla_server_api::api::reentry::open_graphs(state, names.map(str::to_string).to_vec())
            .await?;
    let current = state.read().await;
    Ok(RequestSight {
        authority: GraphReadAuthority::from_verified(verified, &current.isolation)?,
        principal: verified.principal(),
        graphs: open.into_iter().map(|(_, core)| core).collect(),
    })
}

/// The branch as of `engine_version`: the fold of every commit up to it.
pub fn read_at(
    branch: &str,
    chain: &[ChainEntry],
    engine_version: u64,
    sight: &dyn ImageSight,
) -> Result<BranchSnapshot, ServerErrorCode> {
    let end =
        index_of_version(chain, engine_version).ok_or(ServerErrorCode::BranchVersionNotOnChain)?;
    let mut state = VersionState::default();
    let mut writers = Writers::new();
    for (commit, payload) in &chain[..=end] {
        let changes = state.apply_payload(payload.as_deref(), &image_ref(commit));
        note_writers(&mut writers, &changes, &commit.actor);
    }
    state.withhold(&writers, sight);
    Ok(state.snapshot(branch, &chain[end].0))
}

/// The transactions after `from_version` up to `to_version` (`None` bounds are
/// the empty baseline and the head), oldest first.
pub fn transactions(
    chain: &[ChainEntry],
    from_version: Option<u64>,
    to_version: Option<u64>,
    sight: &dyn ImageSight,
) -> Result<Vec<KgTransaction>, ServerErrorCode> {
    let start = match from_version {
        None => 0,
        Some(version) => {
            index_of_version(chain, version).ok_or(ServerErrorCode::BranchVersionNotOnChain)? + 1
        }
    };
    let end = match to_version {
        None => chain.len(),
        Some(version) => {
            index_of_version(chain, version).ok_or(ServerErrorCode::BranchVersionNotOnChain)? + 1
        }
    };
    if end < start {
        return Err(ServerErrorCode::BranchVersionNotOnChain);
    }
    let mut state = VersionState::default();
    let mut writers = Writers::new();
    // The newest image of every node, also of a removed one.
    let mut images = BTreeMap::<String, Vec<u8>>::new();
    let mut out = Vec::new();
    for (position, (commit, payload)) in chain[..end].iter().enumerate() {
        let mut changes = state.apply_payload(payload.as_deref(), &image_ref(commit));
        note_writers(&mut writers, &changes, &commit.actor);
        for change in &changes {
            if let DiffEntity::Node { id } = &change.entity {
                if let Some(image) = state.nodes.get(id) {
                    images.insert(id.clone(), image.clone());
                }
            }
        }
        if position >= start {
            let told = |id: &String| {
                let image = images.get(id);
                let writer = writers.get(id).map(String::as_str);
                sight.of(id, image.map(Vec::as_slice), writer) != RowSight::Hidden
            };
            changes.retain(|change| match &change.entity {
                DiffEntity::Node { id } => told(id),
                DiffEntity::Edge { source, target } => told(source) && told(target),
                DiffEntity::Path { .. } | DiffEntity::Other { .. } => true,
            });
            out.push(KgTransaction {
                commit: commit.clone(),
                changes,
            });
        }
    }
    Ok(out)
}

/// One page of the change feed between two versions.
pub fn diff(
    branch: &str,
    chain: &[ChainEntry],
    request: &BranchDiffRequest,
    page_size: u64,
    sight: &dyn ImageSight,
) -> Result<KgDiff, ServerErrorCode> {
    let spanned = transactions(chain, request.from_version, request.to_version, sight)?;
    let to_version = match (request.to_version, chain.last()) {
        (Some(version), _) => version,
        (None, Some((head, _))) => head.engine_version,
        (None, None) => 0,
    };
    let entries: Vec<KgDiffEntry> = spanned
        .iter()
        .flat_map(|transaction| transaction.changes.iter().cloned())
        .collect();
    let (page, next_offset) = page_of(&entries, request.offset, page_size);
    Ok(KgDiff {
        branch: branch.to_string(),
        from_version: request.from_version,
        to_version,
        commits: spanned.into_iter().map(|t| t.commit).collect(),
        entries: page,
        next_offset,
    })
}

fn refuse(req_id: u64, code: ServerErrorCode) -> Response {
    Response::err(req_id, format!("{}: branch read refused", code.as_str()))
}

/// The chain with each commit's payload, oldest first.
pub(super) async fn load_chain(target: &super::BranchTarget) -> Result<Vec<ChainEntry>, String> {
    let mut entries = Vec::new();
    for commit in target.chain().await? {
        let payload = target.payload(&commit.id).await?;
        entries.push((commit, payload));
    }
    Ok(entries)
}

// Err carries the protocol Response verbatim; boxing ripples through callers (precedent: medulla-h-compute).
#[allow(clippy::result_large_err)]
async fn resolve_chain<'a>(
    state: &Arc<RwLock<ServerState>>,
    req_id: u64,
    verified: &'a VerifiedRequestContext,
    reference: BranchRef,
) -> Result<(Vec<ChainEntry>, RequestSight<'a>), Response> {
    let target = super::resolve_target(state, verified, reference)
        .await
        .map_err(|error| super::target_error_response(req_id, error))?;
    let chain = load_chain(&target)
        .await
        .map_err(|error| Response::err(req_id, error))?;
    let sight = request_sight(
        state,
        verified,
        [&target.target_graph, &target.reference.graph],
    )
    .await
    .map_err(|error| Response::err(req_id, error))?;
    Ok((chain, sight))
}

/// `Method::BranchReadAt`: the branch as of one engine version on its chain.
pub async fn handle_branch_read_at(
    state: &Arc<RwLock<ServerState>>,
    req_id: u64,
    verified: &VerifiedRequestContext,
    request: BranchReadAtRequest,
) -> Response {
    let reference = BranchRef {
        tenant: request.tenant,
        graph: request.graph,
        name: request.branch.clone(),
    };
    let (chain, sight) = match resolve_chain(state, req_id, verified, reference).await {
        Ok(resolved) => resolved,
        Err(refused) => return refused,
    };
    match read_at(&request.branch, &chain, request.engine_version, &sight) {
        Ok(snapshot) => {
            match ResultPayload::of::<
                medulla_protocol_types_result_contract::result_contract::cluster::BranchReadAt,
            >(snapshot)
            {
                Ok(payload) => Response::ok(req_id, payload),
                Err(error) => Response::err(req_id, error),
            }
        }
        Err(code) => refuse(req_id, code),
    }
}

/// `Method::BranchDiff`: the change feed between two versions of one chain.
pub async fn handle_branch_diff(
    state: &Arc<RwLock<ServerState>>,
    req_id: u64,
    verified: &VerifiedRequestContext,
    request: BranchDiffRequest,
) -> Response {
    let reference = BranchRef {
        tenant: request.tenant.clone(),
        graph: request.graph.clone(),
        name: request.branch.clone(),
    };
    let (chain, sight) = match resolve_chain(state, req_id, verified, reference).await {
        Ok(resolved) => resolved,
        Err(refused) => return refused,
    };
    let page_size = medulla_server_api_knob_config::knob_config::knobs().branch_diff_page_size;
    match diff(&request.branch, &chain, &request, page_size, &sight) {
        Ok(feed) => {
            match ResultPayload::of::<
                medulla_protocol_types_result_contract::result_contract::cluster::BranchDiff,
            >(feed)
            {
                Ok(payload) => Response::ok(req_id, payload),
                Err(error) => Response::err(req_id, error),
            }
        }
        Err(code) => refuse(req_id, code),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn node(id: &str) -> Vec<u8> {
        let mutation = Method::AddNode {
            node_id: id.into(),
            properties_msgpack: vec![0x80],
        };
        rmp_serde::to_vec_named(&mutation).unwrap()
    }

    fn remove(id: &str) -> Vec<u8> {
        rmp_serde::to_vec_named(&Method::RemoveNode { node_id: id.into() }).unwrap()
    }

    fn edge(source: &str, target: &str) -> Vec<u8> {
        let mutation = Method::AddEdge {
            source_id: source.into(),
            target_id: target.into(),
            properties_msgpack: vec![0x80],
        };
        rmp_serde::to_vec_named(&mutation).unwrap()
    }

    /// A three-version chain: add a, add b plus an edge, remove a.
    struct Everything;

    impl ImageSight for Everything {
        fn of(&self, _id: &str, _image: Option<&[u8]>, _writer: Option<&str>) -> RowSight {
            RowSight::Full
        }
    }

    fn chain() -> Vec<ChainEntry> {
        let payloads = [node("a"), node("b"), edge("a", "b"), remove("a")];
        let versions = [1u64, 2, 3, 4];
        let mut parent = String::from("base");
        let mut out = Vec::new();
        for (index, payload) in payloads.iter().enumerate() {
            let id = format!("c{index}");
            let commit = BranchCommit::single_parent_commit(
                id.clone(),
                "feature/x",
                parent.clone(),
                versions[index],
                "digest",
                "agent",
                index as u64,
            );
            parent = id;
            out.push((commit, Some(payload.clone())));
        }
        out
    }

    fn ids(snapshot: &BranchSnapshot) -> Vec<&str> {
        snapshot.nodes.iter().map(|n| n.id.as_str()).collect()
    }

    // spec: MEDULLA-BRANCH-MERGE-R006
    #[test]
    fn as_of_reads_each_version_and_refuses_a_version_off_the_chain() {
        let chain = chain();
        assert_eq!(
            ids(&read_at("feature/x", &chain, 1, &Everything).unwrap()),
            ["a"]
        );
        let two = read_at("feature/x", &chain, 2, &Everything).unwrap();
        assert_eq!(ids(&two), ["a", "b"]);
        assert!(two.edges.is_empty());
        let three = read_at("feature/x", &chain, 3, &Everything).unwrap();
        assert_eq!(three.edges.len(), 1);
        let four = read_at("feature/x", &chain, 4, &Everything).unwrap();
        assert_eq!(ids(&four), ["b"]);
        // The removed node took its edge with it.
        assert!(four.edges.is_empty());
        assert_eq!(four.commit.id, "c3");
        assert_eq!(
            read_at("feature/x", &chain, 9, &Everything).unwrap_err(),
            ServerErrorCode::BranchVersionNotOnChain
        );
    }

    // spec: MEDULLA-BRANCH-MERGE-R006
    #[test]
    fn diff_equals_the_intervening_commits() {
        let chain = chain();
        let request = |from, to| BranchDiffRequest {
            tenant: "t".into(),
            graph: "g".into(),
            branch: "feature/x".into(),
            from_version: from,
            to_version: to,
            offset: 0,
        };
        let feed = diff(
            "feature/x",
            &chain,
            &request(Some(1), Some(3)),
            1000,
            &Everything,
        )
        .unwrap();
        let spanned: Vec<&str> = feed.commits.iter().map(|c| c.id.as_str()).collect();
        assert_eq!(spanned, ["c1", "c2"]);
        let shape: Vec<(DiffOperation, String)> = feed
            .entries
            .iter()
            .map(|e| (e.operation, e.image_ref.clone()))
            .collect();
        assert_eq!(
            shape,
            [
                (DiffOperation::Added, "commit:c1".to_string()),
                (DiffOperation::Added, "commit:c2".to_string())
            ]
        );
        // Head diff from the baseline lists every change, deletion included.
        let all = diff("feature/x", &chain, &request(None, None), 1000, &Everything).unwrap();
        assert_eq!(all.to_version, 4);
        let ops: Vec<DiffOperation> = all.entries.iter().map(|e| e.operation).collect();
        assert_eq!(
            ops,
            [
                DiffOperation::Added,
                DiffOperation::Added,
                DiffOperation::Added,
                DiffOperation::Deleted,
                DiffOperation::Deleted
            ]
        );
        // Bounded pages chain by offset.
        let first = diff("feature/x", &chain, &request(None, None), 2, &Everything).unwrap();
        assert_eq!((first.entries.len(), first.next_offset), (2, Some(2)));
        // An inverted or off-chain range refuses.
        assert_eq!(
            diff(
                "feature/x",
                &chain,
                &request(Some(3), Some(1)),
                10,
                &Everything
            )
            .unwrap_err(),
            ServerErrorCode::BranchVersionNotOnChain
        );
        assert_eq!(
            diff(
                "feature/x",
                &chain,
                &request(Some(7), None),
                10,
                &Everything
            )
            .unwrap_err(),
            ServerErrorCode::BranchVersionNotOnChain
        );
    }

    fn props(pairs: &[(&str, &str)]) -> Vec<u8> {
        let map: BTreeMap<&str, &str> = pairs.iter().copied().collect();
        rmp_serde::to_vec_named(&map).unwrap()
    }

    fn state_with(nodes: &[(&str, Vec<u8>)]) -> VersionState {
        let mut state = VersionState::default();
        for (id, bytes) in nodes {
            state.upsert_node(id, bytes, "image");
        }
        state
    }

    // spec: MEDULLA-BRANCH-MERGE-R007
    #[test]
    fn diff_replaces_a_node_so_a_removed_property_is_removed() {
        let before = state_with(&[("n", props(&[("a", "1"), ("b", "2")]))]);
        let after = state_with(&[("n", props(&[("a", "1")]))]);
        let operations = before.operations_to(&after).unwrap();
        assert_eq!(operations.len(), 1);
        // `add_node` replaces the row; `upsert_node` would keep the dropped property.
        assert_eq!(operations[0]["op"], "add_node");
        assert_eq!(operations[0]["properties"], serde_json::json!({"a": "1"}));
        let decoded = medulla_graph_algos::algorithms::decode_batch_operations(
            &rmp_serde::to_vec_named(&operations).unwrap(),
        )
        .unwrap();
        assert!(matches!(
            decoded[0],
            medulla_graph_algos::algorithms::BatchOperation::AddNode { upsert: false, .. }
        ));
        // Applying the operations twice is the same as once: the replay of a retried merge.
        assert_eq!(operations, before.operations_to(&after).unwrap());
    }

    // spec: MEDULLA-BRANCH-MERGE-R007
    #[test]
    fn every_payload_method_is_folded_or_named_unreplayable() {
        let mut state = VersionState::default();
        let batch = serde_json::json!([
            {"op": "add_node", "id": "a", "properties": {"k": "1"}},
            {"op": "upsert_node", "id": "a", "properties": {"j": "2"}},
            {"op": "add_node", "id": "b", "properties": {}},
            {"op": "add_edge", "source": "a", "target": "b", "properties": {}},
            {"op": "remove_node", "id": "b"},
        ]);
        let batch = Method::BatchUpdate {
            operations_msgpack: rmp_serde::to_vec_named(&batch).unwrap(),
        };
        state.apply_payload(Some(&rmp_serde::to_vec_named(&batch).unwrap()), "c0");
        assert!(state.unreplayable().is_empty());
        // The upsert merged over the node and the removal took the edge with it.
        assert_eq!(state.nodes.len(), 1);
        let merged: BTreeMap<String, String> = rmp_serde::from_slice(&state.nodes["a"]).unwrap();
        assert_eq!(merged.len(), 2);
        assert!(state.edges.is_empty());

        let invalidate = Method::InvalidateEdge {
            source_id: "a".into(),
            target_id: "b".into(),
            relationship: "rel".into(),
            invalid_at: 5,
            tx_now: 6,
        };
        state.apply_payload(Some(&rmp_serde::to_vec_named(&invalidate).unwrap()), "c1");
        let embedding = serde_json::json!([{"op": "add_embedding", "id": "a", "embedding": [1.0]}]);
        let embedding = Method::BatchUpdate {
            operations_msgpack: rmp_serde::to_vec_named(&embedding).unwrap(),
        };
        state.apply_payload(Some(&rmp_serde::to_vec_named(&embedding).unwrap()), "c2");
        state.apply_payload(None, "c3");
        let named: Vec<&str> = state.unreplayable().iter().map(String::as_str).collect();
        assert_eq!(
            named,
            ["BatchUpdate.add_embedding", "InvalidateEdge", "unrecorded"]
        );
    }

    // spec: MEDULLA-BRANCH-MERGE-R007
    // spec: MEDULLA-FEDERATED-QUERY-R752.6
    #[test]
    fn a_part_written_on_a_branch_is_laid_over_the_row_of_the_base() {
        let text = |value: &str| serde_json::json!({"text": value});
        let batch = |operations: serde_json::Value| Method::BatchUpdate {
            operations_msgpack: rmp_serde::to_vec_named(&operations).unwrap(),
        };
        let upsert = |id: &str, value: &str| {
            batch(serde_json::json!([{"op": "upsert_node", "id": id, "properties": text(value)}]))
        };
        let row =
            |title: &str| rmp_serde::to_vec_named(&serde_json::json!({"title": title})).unwrap();
        let add = |id: &str| Method::AddNode {
            node_id: id.into(),
            properties_msgpack: row("whole"),
        };
        let create = |id: &str| Method::CreateNodeIfAbsent {
            node_id: id.into(),
            properties_msgpack: row("created"),
        };
        let remove = Method::RemoveNode {
            node_id: "removed".into(),
        };
        let mut state = VersionState::default();
        for write in [
            upsert("part", "one"),
            upsert("part", "two"),
            create("there"),
            create("new"),
            add("replaced"),
            upsert("replaced", "three"),
            remove,
            upsert("removed", "four"),
        ] {
            state.apply_mutation(&write, "image");
        }
        let held = ["part", "there", "replaced", "removed"];
        let base = held.map(|id| (id.to_string(), row("base"))).into();
        state.complete_over(&base).unwrap();
        let rows: Vec<(String, serde_json::Value)> = state
            .nodes
            .iter()
            .map(|(id, bytes)| (id.clone(), rmp_serde::from_slice(bytes).unwrap()))
            .collect();
        let expected = [
            ("new", serde_json::json!({"title": "created"})),
            ("part", serde_json::json!({"title": "base", "text": "two"})),
            ("removed", text("four")),
            (
                "replaced",
                serde_json::json!({"title": "whole", "text": "three"}),
            ),
            ("there", serde_json::json!({"title": "base"})),
        ];
        assert_eq!(rows, expected.map(|(id, row)| (id.to_string(), row)));
    }

    #[test]
    fn trunk_operations_remove_what_the_branch_removed() {
        let mut state = VersionState::default();
        state.apply_payload(Some(&remove("base-node")), "c0");
        state.apply_payload(Some(&node("fresh")), "c1");
        let operations = state.trunk_operations().unwrap();
        assert_eq!(
            operations[0],
            serde_json::json!({"op": "remove_node", "id": "base-node"})
        );
        assert_eq!(operations[1]["op"], "add_node");
        assert_eq!(operations[1]["id"], "fresh");
        // A node removed and added again is added, not removed.
        state.apply_payload(Some(&node("base-node")), "c2");
        assert!(state
            .trunk_operations()
            .unwrap()
            .iter()
            .all(|operation| operation["op"] != "remove_node"));
    }
}
