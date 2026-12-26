//! The row-delta segments of a staged graph (MEDULLA-FEDERATED-QUERY-R747.2).
//!
//! The committed content is the rows of the new graph that differ from the rows already
//! stored: every row for a replace, the changed and new rows for a merge. They arrive part by
//! part and are cut into bounded segments, which go to two files: the segments of the nodes are
//! read before those of the edges, so an edge never meets a segment that lacks its endpoint. One
//! segment of each kind is in memory (MEDULLA-FEDERATED-QUERY-R747.6).

use std::collections::{BTreeMap, HashMap};
use std::path::Path;
use std::sync::Arc;

use medulla_graph_core::graph::{ChangedRows, GraphCore, GraphSnapshot};
use medulla_kernel::graph_delta::{GraphRowDelta, StagedDeltaSource};
use medulla_protocol_types::protocol::Method;
use medulla_server_api_knob_config::caller_rows::PartRows;
use medulla_server_mutation::mutation_batch::{SegmentSpill, SpillReader, StagedSegmentSet};

/// Rows in one segment at most.
const SEGMENT_ROWS: usize = 20_000;
/// Bytes of row properties one segment aims at; a single larger row still travels alone.
const SEGMENT_BYTES: usize = 8 * 1024 * 1024;

type Properties = Arc<Vec<u8>>;
type EdgeKey = (String, String);
type EdgeGroups = BTreeMap<EdgeKey, Vec<Properties>>;

fn edge_groups(edges: Vec<(String, String, Properties)>) -> EdgeGroups {
    let mut groups = EdgeGroups::new();
    for (source, target, properties) in edges {
        groups.entry((source, target)).or_default().push(properties);
    }
    groups
}

fn empty_snapshot() -> GraphSnapshot {
    GraphCore::new().snapshot()
}

/// The segments of one kind of rows, and the rows of the segment that is not full yet.
struct Cut {
    spill: SegmentSpill,
    before: GraphSnapshot,
    after: GraphSnapshot,
    rows: usize,
    bytes: usize,
}

impl Cut {
    fn create(path: std::path::PathBuf) -> Result<Self, String> {
        Ok(Self {
            spill: SegmentSpill::create(path)?,
            before: empty_snapshot(),
            after: empty_snapshot(),
            rows: 0,
            bytes: 0,
        })
    }

    /// Note one more row of `bytes` bytes, and write the segment when it is full.
    fn noted(&mut self, bytes: usize) -> Result<(), String> {
        self.rows += 1;
        self.bytes += bytes;
        if self.rows < SEGMENT_ROWS && self.bytes < SEGMENT_BYTES {
            return Ok(());
        }
        self.write()
    }

    fn write(&mut self) -> Result<(), String> {
        if self.rows == 0 {
            return Ok(());
        }
        let before = std::mem::replace(&mut self.before, empty_snapshot());
        let after = std::mem::replace(&mut self.after, empty_snapshot());
        (self.rows, self.bytes) = (0, 0);
        self.spill
            .push(&GraphRowDelta::between(&before, &after)?.to_msgpack()?)
    }
}

/// The rows a staged commit writes, in files that are removed when this is dropped.
pub struct StagedGraphSegments {
    nodes: Cut,
    edges: Cut,
    max_total_bytes: u64,
}

impl StagedGraphSegments {
    /// No rows yet, in files under `directory`. A commit of more than `max_total_bytes` is
    /// refused.
    pub fn create(directory: &Path, max_total_bytes: u64) -> Result<Self, String> {
        Ok(Self {
            nodes: Cut::create(directory.join("nodes.spill"))?,
            edges: Cut::create(directory.join("edges.spill"))?,
            max_total_bytes,
        })
    }

    /// Add the rows of `after` that differ from those the graph held (`before`).
    pub fn push(&mut self, rows: PartRows) -> Result<(), String> {
        let PartRows { before, mut after } = rows;
        // The store keeps its rows by id, and writes them fastest in that order.
        after
            .nodes
            .sort_unstable_by(|left, right| left.0.cmp(&right.0));
        let mut held: HashMap<String, Properties> = before.nodes.into_iter().collect();
        for (id, properties) in after.nodes {
            let stored = held.remove(&id);
            if stored.as_ref() == Some(&properties) {
                continue;
            }
            let bytes = id.len() + properties.len();
            if let Some(stored) = stored {
                self.nodes.before.nodes.push((id.clone(), stored));
            }
            self.nodes.after.nodes.push((id, properties));
            self.nodes.noted(bytes)?;
        }
        // The violation log drops its oldest records; no other row of a commit goes away.
        for (id, stored) in held {
            let bytes = id.len();
            self.nodes.before.nodes.push((id, stored));
            self.nodes.noted(bytes)?;
        }
        let mut held = edge_groups(before.edges);
        for (key, group) in edge_groups(after.edges) {
            let stored = held.remove(&key).unwrap_or_default();
            if stored == group {
                continue;
            }
            let mut bytes = 0;
            for (group, snapshot) in [
                (stored, &mut self.edges.before),
                (group, &mut self.edges.after),
            ] {
                for properties in group {
                    bytes += key.0.len() + key.1.len() + properties.len();
                    snapshot
                        .edges
                        .push((key.0.clone(), key.1.clone(), properties));
                }
            }
            self.edges.noted(bytes)?;
        }
        Ok(())
    }

    /// Bytes of the segments written so far.
    pub fn bytes(&self) -> u64 {
        self.nodes.spill.bytes() + self.edges.spill.bytes()
    }

    /// Write what is left. The segments are read after this.
    pub fn finish(&mut self) -> Result<(), String> {
        for cut in [&mut self.nodes, &mut self.edges] {
            cut.write()?;
            cut.spill.finish()?;
        }
        Ok(())
    }

    fn reads_changed(&self, changed: &ChangedRows) -> Result<bool, String> {
        let mut segments = self.open()?;
        let node = |id: &String| changed.nodes.contains(id);
        while let Some(segment) = segments.next_segment()? {
            let delta = GraphRowDelta::from_msgpack(&segment)?;
            if delta.operations().iter().any(|operation| match operation {
                Method::AddNode { node_id, .. } | Method::RemoveNode { node_id } => node(node_id),
                Method::AddEdge {
                    source_id,
                    target_id,
                    ..
                }
                | Method::RemoveEdge {
                    source_id,
                    target_id,
                    ..
                } => {
                    node(source_id)
                        || node(target_id)
                        || changed
                            .edges
                            .contains(&(source_id.clone(), target_id.clone()))
                }
                _ => true,
            }) {
                return Ok(true);
            }
        }
        Ok(false)
    }
}

impl StagedSegmentSet for StagedGraphSegments {
    fn open(&self) -> Result<Box<dyn StagedDeltaSource>, String> {
        Ok(Box::new(SegmentReader {
            nodes: Some(self.nodes.spill.open()?),
            edges: self.edges.spill.open()?,
            max_total_bytes: self.max_total_bytes,
        }))
    }

    /// Rows that can not be read again count as met, so the commit is prepared anew or refused.
    fn meets(&self, changed: &ChangedRows) -> bool {
        self.reads_changed(changed).unwrap_or(true)
    }
}

struct SegmentReader {
    nodes: Option<SpillReader>,
    edges: SpillReader,
    max_total_bytes: u64,
}

impl StagedDeltaSource for SegmentReader {
    fn next_segment(&mut self) -> Result<Option<Vec<u8>>, String> {
        if let Some(nodes) = self.nodes.as_mut() {
            if let Some(segment) = nodes.next_segment()? {
                return Ok(Some(segment));
            }
            self.nodes = None;
        }
        self.edges.next_segment()
    }

    fn max_total_bytes(&self) -> u64 {
        self.max_total_bytes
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

    fn staged(
        name: &str,
        before: GraphSnapshot,
        after: GraphSnapshot,
    ) -> (std::path::PathBuf, StagedGraphSegments) {
        let directory =
            std::env::temp_dir().join(format!("medulla-segments-{name}-{}", std::process::id()));
        let mut set = StagedGraphSegments::create(&directory, u64::MAX).unwrap();
        set.push(PartRows { before, after }).unwrap();
        set.finish().unwrap();
        (directory, set)
    }

    // spec: MEDULLA-FEDERATED-QUERY-R747.2
    #[test]
    fn a_replace_carries_every_row_and_a_merge_only_the_changed_ones() {
        let stored = snapshot(&[("a", 1), ("b", 2)], &[("a", "b")]);
        let new = snapshot(&[("a", 1), ("b", 3), ("c", 4)], &[("a", "b"), ("b", "c")]);

        // A replace writes all three nodes and both edges, nodes before edges.
        let (at, replace) = staged("replace", empty_snapshot(), new.clone());
        let segments = operations(&replace);
        assert_eq!(segments.len(), 2);
        assert!(segments[0].iter().all(|op| op == "AddNode"));
        assert!(segments[1].iter().all(|op| op == "AddEdge"));

        // A merge writes the changed node `b`, the new node `c` and the new edge only.
        let (merge_at, merge) = staged("merge", stored, new);
        let rows: usize = operations(&merge).iter().map(Vec::len).sum();
        assert_eq!(rows, 2 + 1);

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

        // A row that changed beside the commit is met when the commit writes it or ends at it.
        let changed = |id: &str| ChangedRows {
            nodes: [id.to_string()].into(),
            ..ChangedRows::default()
        };
        assert!(merge.meets(&changed("b")));
        assert!(merge.meets(&changed("c")));
        assert!(!merge.meets(&changed("a")));
        drop((replace, merge));
        for directory in [at, merge_at] {
            assert_eq!(std::fs::read_dir(&directory).unwrap().count(), 0);
            std::fs::remove_dir_all(directory).unwrap();
        }
    }
}
