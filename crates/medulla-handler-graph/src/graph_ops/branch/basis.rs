//! What `main` held where a branch first wrote (MEDULLA-BRANCH-MERGE-R012).
//!
//! A graph keeps no history of its edges, so a merge cannot read what `main` held between two
//! nodes when the branch was cut. The branch keeps it: with its first write between two nodes,
//! or its removal of a node, it records a digest of the edges `main` holds there. The merge
//! compares the record with the edges `main` holds then. Of a node it keeps the row that `main`
//! held at the cut: the history of the rows lives in memory and ends with the process. The record
//! is a history row of the branch, committed with the write, so it lives as long as the branch.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use medulla_graph_core::graph::GraphCore;
use medulla_method_contract::contract::canonical_json_bytes;
use medulla_protocol_types::protocol::Method;
use medulla_server_api::state::ServerState;
use medulla_types::msgpack::decode_property_value;
use serde_json::Value;
use sha2::{Digest, Sha256};
use tokio::sync::RwLock;

use super::time_travel::VersionState;

/// The history rows of a branch that hold what `main` held.
pub(super) const BASIS_ROWS: &str = "main-held:";
/// The record of a place that `main` already changed after the branch was cut.
const MOVED: &str = "moved";

/// A place whose edges a branch changes.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Place {
    /// Every edge from the first node to the second.
    Pair(String, String),
    /// Every edge of a node that the branch removes.
    Node(String),
}

impl Place {
    fn row_key(&self) -> String {
        match self {
            Self::Pair(source, target) => {
                format!("{BASIS_ROWS}pair:{}:{source}:{target}", source.len())
            }
            Self::Node(id) => format!("{BASIS_ROWS}node:{id}"),
        }
    }

    fn pairs(&self, core: &GraphCore) -> BTreeSet<(String, String)> {
        match self {
            Self::Pair(source, target) => BTreeSet::from([(source.clone(), target.clone())]),
            Self::Node(id) => core.incident_pairs(id),
        }
    }

    /// The edges `core` holds at this place as canonical JSON, in a stable order.
    fn edges(&self, core: &GraphCore) -> Vec<(String, String, Vec<u8>)> {
        let pairs = self.pairs(core);
        let mut edges = Vec::new();
        for (source, target) in pairs {
            // The digest outlives the process, so it covers what an edge says and not its bytes.
            let said = |image: Vec<u8>| match decode_property_value(&image) {
                Ok(edge) => canonical_json_bytes(&edge),
                Err(_) => image,
            };
            let between = core.get_edge_properties(&source, &target);
            let mut between: Vec<Vec<u8>> = between.into_iter().map(said).collect();
            between.sort_unstable();
            edges.extend(
                between
                    .into_iter()
                    .map(|image| (source.clone(), target.clone(), image)),
            );
        }
        edges
    }

    /// A digest of the edges `core` holds at this place, with their properties and times.
    pub fn digest(&self, core: &GraphCore) -> String {
        let mut hasher = Sha256::new();
        for (source, target, image) in self.edges(core) {
            for part in [source.as_bytes(), target.as_bytes(), image.as_slice()] {
                hasher.update((part.len() as u64).to_be_bytes());
                hasher.update(part);
            }
        }
        hex::encode(hasher.finalize())
    }

    /// Whether an edge of this place was written or closed after `cut_ms`. An edge that was
    /// removed since then leaves nothing to see here.
    fn moved_since(&self, core: &GraphCore, cut_ms: u64) -> bool {
        let pairs = self.pairs(core).into_iter();
        let mut images =
            pairs.flat_map(|(source, target)| core.get_edge_properties(&source, &target));
        images.any(|image| {
            decode_property_value(&image).is_ok_and(|edge| {
                ["tx_from", "tx_to"].iter().any(|key| {
                    edge.get(*key)
                        .and_then(Value::as_u64)
                        .is_some_and(|at| at > cut_ms)
                })
            })
        })
    }
}

/// The key of the record of the node `id`.
fn node_key(id: &str) -> String {
    format!("{BASIS_ROWS}row:{id}")
}

/// The row of a node as a record holds it: nothing for a node that `main` did not hold.
fn node_record(row: Option<&[u8]>) -> Vec<u8> {
    row.map_or_else(Vec::new, |row| [&[1], row].concat())
}

/// The row of the node `id` that `main` held at the cut. `None` when nobody knows it any more.
pub(super) fn node_at_cut(
    main: &GraphCore,
    id: &str,
    base_version: u64,
    record: &BTreeMap<String, Vec<u8>>,
) -> Option<Option<Vec<u8>>> {
    match record.get(&node_key(id)) {
        Some(held) => Some(held.split_first().map(|(_, row)| row.to_vec())),
        None => {
            let held = main.node_properties_at(id, base_version).ok()?;
            Some(held.map(|row| row.as_ref().clone()))
        }
    }
}

/// `row` as neither side of a merge holds it. It stands for a row at the cut that nobody knows,
/// so the merge names the node and does not write over what `main` holds.
pub(super) fn held_by_nobody(row: &[u8]) -> Result<Vec<u8>, String> {
    let mut row = decode_property_value(row)
        .map_err(|_| format!("INTERNAL: {} bytes of a node row do not decode", row.len()))?;
    if let Some(row) = row.as_object_mut() {
        row.insert("\0unknown at the cut".to_string(), Value::Bool(true));
    }
    rmp_serde::to_vec_named(&row).map_err(|error| error.to_string())
}

/// What `main`, the graph `graph`, holds now at every place that `mutation` changes, and what it
/// held at the cut of every node written, as history rows of the branch that was cut at
/// `base_version` and made at `created_at_ms`.
pub async fn record_of_main(
    state: &Arc<RwLock<ServerState>>,
    graph: &str,
    (base_version, created_at_ms): (u64, u64),
    mutation: &Method,
) -> Result<Vec<(String, Vec<u8>)>, String> {
    let mut write = VersionState::default();
    write.apply_mutation(mutation, "");
    let (places, nodes) = (write.edge_places(), write.touched_nodes());
    if places.is_empty() && nodes.is_empty() {
        return Ok(Vec::new());
    }
    let core = {
        let _open =
            medulla_server_api::api::reentry::open_graphs(state, vec![graph.to_string()]).await?;
        let state = state.read().await;
        let entry = state.registry.get(graph);
        entry.map(|entry| Arc::clone(&entry.core))
    }
    .ok_or_else(|| format!("graph {graph} is not loaded"))?;
    let cut_ms = core
        .committed_at_ms(base_version)
        .and_then(|at| u64::try_from(at).ok())
        .map_or(created_at_ms, |at| at.min(created_at_ms));
    let record = |place: Place| {
        let held = if place.moved_since(&core, cut_ms) {
            MOVED.to_string()
        } else {
            place.digest(&core)
        };
        (place.row_key(), held.into_bytes())
    };
    let of_node = |id: &String| {
        let held = core.node_properties_at(id, base_version).ok()?;
        let held = node_record(held.as_ref().map(|row| row.as_slice()));
        Some((node_key(id), held))
    };
    let mut rows: Vec<_> = nodes.iter().filter_map(of_node).collect();
    rows.extend(places.into_iter().map(record));
    Ok(rows)
}

/// What a merge into `main` does at each place the branch changed edges.
pub(super) struct EdgePlan {
    /// The places `main` changed too; its edges stay.
    pub conflicts: BTreeSet<Place>,
    /// The places `main` already holds as the branch leaves them.
    pub settled: BTreeSet<Place>,
    /// The digest of `main`'s edges at every other place, which the commit compares again.
    pub planned_on: BTreeMap<Place, String>,
}

/// Compare `main` with the record of the branch, and where the branch has landed, with what it
/// landed. `landed` is the branch as `main` took it over the last time, when it did.
pub(super) fn compare(
    main: &GraphCore,
    source: &VersionState,
    landed: Option<&VersionState>,
    record: &BTreeMap<String, Vec<u8>>,
) -> EdgePlan {
    let mut plan = EdgePlan {
        conflicts: BTreeSet::new(),
        settled: BTreeSet::new(),
        planned_on: BTreeMap::new(),
    };
    let landed = landed.map(|landed| (landed, landed.edge_places()));
    for place in source.edge_places() {
        let digest = place.digest(main);
        // What the branch landed at a place replaces the record made before it landed.
        let unchanged = match &landed {
            Some((landed, places)) if places.contains(&place) => landed.is_held_at(&place, main),
            _ => record.get(&place.row_key()).map(Vec::as_slice) == Some(digest.as_bytes()),
        };
        if source.is_held_at(&place, main) {
            plan.settled.insert(place);
        } else if unchanged {
            plan.planned_on.insert(place, digest);
        } else {
            plan.conflicts.insert(place);
        }
    }
    plan
}

/// Whether two images say the same of an edge. The engine stamps a stored edge with the time it
/// was written, and one without a time of its own holds from then on; neither is a difference.
pub(super) fn same_edge(left: &[u8], right: &[u8]) -> bool {
    let said = |image: &[u8]| {
        let Ok(Value::Object(mut edge)) = decode_property_value(image) else {
            return None;
        };
        let written = edge.remove("tx_from");
        if written.is_some() && edge.get("valid_from") == written.as_ref() {
            edge.remove("valid_from");
        }
        Some(edge)
    };
    match (said(left), said(right)) {
        (Some(left), Some(right)) => left == right,
        _ => left == right,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec: MEDULLA-BRANCH-MERGE-R012
    #[test]
    fn a_node_is_compared_with_the_row_main_held_at_the_cut() {
        let row = rmp_serde::to_vec_named(&serde_json::json!({"type": "Part", "n": 1})).unwrap();
        let main = GraphCore::new();
        main.add_node("kept".to_string(), row.clone());
        let written_again = BTreeMap::from([
            (node_key("kept"), node_record(Some(b"at the cut"))),
            (node_key("new"), node_record(None)),
        ]);
        let at_cut = |id, version| node_at_cut(&main, id, version, &written_again);
        assert_eq!(at_cut("kept", 0), Some(Some(b"at the cut".to_vec())));
        assert_eq!(at_cut("new", 0), Some(None));

        // Without a record the history in memory answers, and nobody a version it does not reach.
        let nothing = BTreeMap::new();
        let now = main.version();
        assert_eq!(
            node_at_cut(&main, "kept", now, &nothing),
            Some(Some(row.clone()))
        );
        assert_eq!(node_at_cut(&main, "kept", now + 1, &nothing), None);

        let unlike = held_by_nobody(&row).unwrap();
        let unlike = decode_property_value(&unlike).unwrap();
        assert_eq!((&unlike["type"], &unlike["n"]), (&"Part".into(), &1.into()));
        assert_ne!(unlike, decode_property_value(&row).unwrap());
    }
}
