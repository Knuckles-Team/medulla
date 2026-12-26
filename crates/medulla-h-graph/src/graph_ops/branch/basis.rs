//! What `main` held where a branch first wrote (MEDULLA-BRANCH-MERGE-R012).
//!
//! A graph keeps no history of its edges, so a merge cannot read what `main` held between two
//! nodes when the branch was cut. The branch keeps it: with its first write between two nodes,
//! or its removal of a node, it records a digest of the edges `main` holds there. The merge
//! compares the record with the edges `main` holds then. The record is a history row of the
//! branch, committed with the write, so it lives as long as the branch.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use medulla_graph_core::graph::GraphCore;
use medulla_protocol_types::protocol::Method;
use medulla_server_api::state::ServerState;
use medulla_types::msgpack::decode_property_value;
use medulla_types_contract::contract::canonical_json_bytes;
use serde_json::Value;
use sha2::{Digest, Sha256};
use tokio::sync::RwLock;

use super::time_travel::VersionState;

/// The history rows of a branch that hold what `main` held.
pub(super) const BASIS_ROWS: &str = "main-edges:";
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

/// The places whose edges the branch write `mutation` changes.
fn places_of(mutation: &Method) -> BTreeSet<Place> {
    let mut write = VersionState::default();
    write.apply_mutation(mutation, "");
    write.edge_places()
}

/// What `main`, the graph `graph`, holds now at every place that `mutation` changes, as history
/// rows of the branch that was cut at `base_version` and made at `created_at_ms`.
pub async fn record_of_main(
    state: &Arc<RwLock<ServerState>>,
    graph: &str,
    (base_version, created_at_ms): (u64, u64),
    mutation: &Method,
) -> Result<Vec<(String, Vec<u8>)>, String> {
    let places = places_of(mutation);
    if places.is_empty() {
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
    Ok(places.into_iter().map(record).collect())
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

/// Compare `main` with the record of the branch. `landed` is the branch as `main` took it over
/// the last time, when it did.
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
    for place in source.edge_places() {
        let digest = place.digest(main);
        let unchanged = record.get(&place.row_key()).map(Vec::as_slice) == Some(digest.as_bytes());
        if source.is_held_at(&place, main) {
            plan.settled.insert(place);
        } else if unchanged || landed.is_some_and(|landed| landed.is_held_at(&place, main)) {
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
