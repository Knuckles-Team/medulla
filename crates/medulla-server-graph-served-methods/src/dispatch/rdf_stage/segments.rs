//! The row-delta segments of a staged graph (MEDULLA-FEDERATED-QUERY-R747.2).
//!
//! The committed content is the rows of the new graph that differ from the rows already
//! stored: every row for a replace, the changed and new rows for a merge. They are cut into
//! ordered, bounded segments, node rows first and edge rows after, so an edge never meets a
//! segment that lacks its endpoint. Each reader built by [`StagedSegmentSet::open`] encodes
//! one segment at a time, so only one segment is resident beyond the graph itself.

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use medulla_graph_core::graph::{ChangedRows, GraphCore, GraphSnapshot};
use medulla_kernel::graph_delta::{GraphRowDelta, StagedDeltaSource};
use medulla_server_mutation::mutation_batch::StagedSegmentSet;

/// Rows in one segment at most.
const SEGMENT_ROWS: usize = 20_000;
/// Bytes of row properties one segment aims at; a single larger row still travels alone.
const SEGMENT_BYTES: usize = 8 * 1024 * 1024;

type Properties = Arc<Vec<u8>>;
type EdgeKey = (String, String);
type EdgeGroups = BTreeMap<EdgeKey, Vec<Properties>>;

fn edge_groups(snapshot: &GraphSnapshot) -> EdgeGroups {
    let mut groups = EdgeGroups::new();
    for (source, target, properties) in &snapshot.edges {
        groups
            .entry((source.clone(), target.clone()))
            .or_default()
            .push(properties.clone());
    }
    groups
}

/// The rows a staged commit writes, ready to be read as segments.
pub struct StagedGraphSegments {
    rows: Arc<Rows>,
}

struct Rows {
    after_nodes: Vec<(String, Properties)>,
    changed_nodes: Vec<usize>,
    before_nodes: HashMap<String, Properties>,
    after_edges: EdgeGroups,
    before_edges: EdgeGroups,
    changed_edges: Vec<EdgeKey>,
    max_total_bytes: u64,
}

impl StagedGraphSegments {
    /// The rows of `after` that differ from `base` (`None` for a replace: every row).
    pub fn new(base: Option<&GraphSnapshot>, after: GraphSnapshot, max_total_bytes: u64) -> Self {
        let before_nodes: HashMap<String, Properties> = base
            .map(|snapshot| snapshot.nodes.iter().cloned().collect())
            .unwrap_or_default();
        let before_edges = base.map(edge_groups).unwrap_or_default();
        let after_edges = edge_groups(&after);
        let changed_nodes = after
            .nodes
            .iter()
            .enumerate()
            .filter(|(_, (id, properties))| {
                before_nodes
                    .get(id)
                    .is_none_or(|stored| stored.as_slice() != properties.as_slice())
            })
            .map(|(index, _)| index)
            .collect();
        let changed_edges = after_edges
            .iter()
            .filter(|(key, groups)| before_edges.get(*key) != Some(*groups))
            .map(|(key, _)| key.clone())
            .collect();
        Self {
            rows: Arc::new(Rows {
                after_nodes: after.nodes,
                changed_nodes,
                before_nodes,
                after_edges,
                before_edges,
                changed_edges,
                max_total_bytes,
            }),
        }
    }

    /// Rows the segments carry in all: changed nodes plus changed edge groups.
    #[cfg(test)]
    pub fn rows(&self) -> usize {
        self.rows.changed_nodes.len() + self.rows.changed_edges.len()
    }
}

impl StagedSegmentSet for StagedGraphSegments {
    fn open(&self) -> Result<Box<dyn StagedDeltaSource>, String> {
        Ok(Box::new(SegmentReader {
            set: Arc::clone(&self.rows),
            node_at: 0,
            edge_at: 0,
        }))
    }

    fn meets(&self, changed: &ChangedRows) -> bool {
        let rows = &self.rows;
        let node = |id: &String| changed.nodes.contains(id);
        rows.changed_nodes
            .iter()
            .any(|at| node(&rows.after_nodes[*at].0))
            || rows
                .changed_edges
                .iter()
                .any(|key| changed.edges.contains(key) || node(&key.0) || node(&key.1))
    }
}

struct SegmentReader {
    set: Arc<Rows>,
    node_at: usize,
    edge_at: usize,
}

fn empty_snapshot() -> GraphSnapshot {
    GraphCore::new().snapshot()
}

impl SegmentReader {
    fn node_segment(&mut self) -> Result<Vec<u8>, String> {
        let set = Arc::clone(&self.set);
        let (mut before, mut after) = (empty_snapshot(), empty_snapshot());
        let (mut rows, mut bytes) = (0, 0);
        while self.node_at < set.changed_nodes.len() && rows < SEGMENT_ROWS && bytes < SEGMENT_BYTES
        {
            let (id, properties) = &set.after_nodes[set.changed_nodes[self.node_at]];
            if let Some(stored) = set.before_nodes.get(id) {
                before.nodes.push((id.clone(), stored.clone()));
            }
            after.nodes.push((id.clone(), properties.clone()));
            bytes += id.len() + properties.len();
            rows += 1;
            self.node_at += 1;
        }
        GraphRowDelta::between(&before, &after)?.to_msgpack()
    }

    fn edge_segment(&mut self) -> Result<Vec<u8>, String> {
        let set = Arc::clone(&self.set);
        let (mut before, mut after) = (empty_snapshot(), empty_snapshot());
        let (mut rows, mut bytes) = (0, 0);
        while self.edge_at < set.changed_edges.len() && rows < SEGMENT_ROWS && bytes < SEGMENT_BYTES
        {
            let key = &set.changed_edges[self.edge_at];
            for (groups, snapshot) in [
                (&set.before_edges, &mut before),
                (&set.after_edges, &mut after),
            ] {
                for properties in groups.get(key).into_iter().flatten() {
                    snapshot
                        .edges
                        .push((key.0.clone(), key.1.clone(), properties.clone()));
                    bytes += key.0.len() + key.1.len() + properties.len();
                }
            }
            rows += 1;
            self.edge_at += 1;
        }
        GraphRowDelta::between(&before, &after)?.to_msgpack()
    }
}

impl StagedDeltaSource for SegmentReader {
    fn next_segment(&mut self) -> Result<Option<Vec<u8>>, String> {
        if self.node_at < self.set.changed_nodes.len() {
            return self.node_segment().map(Some);
        }
        if self.edge_at < self.set.changed_edges.len() {
            return self.edge_segment().map(Some);
        }
        Ok(None)
    }

    fn max_total_bytes(&self) -> u64 {
        self.set.max_total_bytes
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn node(id: &str, value: i64) -> (String, Properties) {
        (
            id.to_string(),
            Arc::new(rmp_serde::to_vec_named(&serde_json::json!({ "n": value })).unwrap()),
        )
    }

    fn snapshot(nodes: &[(&str, i64)], edges: &[(&str, &str)]) -> GraphSnapshot {
        let mut snapshot = empty_snapshot();
        snapshot.nodes = nodes.iter().map(|(id, value)| node(id, *value)).collect();
        snapshot.edges = edges
            .iter()
            .map(|(source, target)| {
                (
                    source.to_string(),
                    target.to_string(),
                    Arc::new(rmp_serde::to_vec_named(&serde_json::json!({"r": "p"})).unwrap()),
                )
            })
            .collect();
        snapshot
    }

    fn operations(set: &StagedGraphSegments) -> Vec<Vec<String>> {
        let mut reader = set.open().unwrap();
        let mut segments = Vec::new();
        while let Some(bytes) = reader.next_segment().unwrap() {
            let delta = GraphRowDelta::from_msgpack(&bytes).unwrap();
            segments.push(
                delta
                    .operations()
                    .iter()
                    .map(|operation| {
                        format!("{operation:?}")
                            .split(' ')
                            .next()
                            .unwrap()
                            .to_string()
                    })
                    .collect(),
            );
        }
        segments
    }

    // spec: MEDULLA-FEDERATED-QUERY-R747.2
    #[test]
    fn a_replace_carries_every_row_and_a_merge_only_the_changed_ones() {
        let stored = snapshot(&[("a", 1), ("b", 2)], &[("a", "b")]);
        let new = snapshot(&[("a", 1), ("b", 3), ("c", 4)], &[("a", "b"), ("b", "c")]);

        // A replace writes all three nodes and both edges, nodes before edges.
        let replace = StagedGraphSegments::new(None, new.clone(), u64::MAX);
        assert_eq!(replace.rows(), 3 + 2);
        let segments = operations(&replace);
        assert_eq!(segments.len(), 2);
        assert!(segments[0].iter().all(|op| op == "AddNode"));
        assert!(segments[1].iter().all(|op| op == "AddEdge"));

        // A merge writes the changed node `b`, the new node `c` and the new edge only.
        let merge = StagedGraphSegments::new(Some(&stored), new.clone(), u64::MAX);
        assert_eq!(merge.rows(), 2 + 1);

        // Two reads of one set are byte-identical, as the digest pass and the commit need.
        let read = |set: &StagedGraphSegments| {
            let mut reader = set.open().unwrap();
            let mut all = Vec::new();
            while let Some(bytes) = reader.next_segment().unwrap() {
                all.push(bytes);
            }
            all
        };
        assert_eq!(read(&merge), read(&merge));
    }
}
