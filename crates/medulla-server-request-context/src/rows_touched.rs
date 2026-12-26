//! What one part of a commit read and what another wrote (MEDULLA-TYPED-PACKS-R106.13).
//!
//! Two parts that were prepared side by side over one state of a graph may be committed one after
//! the other only when the later one read nothing that the earlier one wrote. A read of something
//! that is not there counts too: another part may have added it.

use std::collections::{HashMap, HashSet};

use medulla_graph_core::graph::WrittenRows;
use medulla_protocol_types::protocol::Method;

/// The content of a node, or that it is absent.
const CONTENT: u8 = 1;
/// Which edges leave a node.
const LEAVING: u8 = 1 << 1;
/// Which edges enter a node.
const ENTERING: u8 = 1 << 2;
/// The edges between a node and another one that has this mark.
const BETWEEN: u8 = 1 << 3;

/// What a statement read of a graph.
#[derive(Clone, Debug, Default)]
pub struct RowsRead {
    nodes: HashMap<String, u8>,
    everything: bool,
}

impl RowsRead {
    fn mark(&mut self, id: &str, part: u8) {
        match self.nodes.get_mut(id) {
            Some(parts) => *parts |= part,
            None => drop(self.nodes.insert(id.to_string(), part)),
        }
    }

    /// The content of the node was read, or that the graph has none.
    pub fn content(&mut self, id: &str) {
        self.mark(id, CONTENT);
    }

    /// The edges that leave the node were listed.
    pub fn leaving(&mut self, id: &str) {
        self.mark(id, CONTENT | LEAVING);
    }

    /// The edges that enter the node were listed.
    pub fn entering(&mut self, id: &str) {
        self.mark(id, CONTENT | ENTERING);
    }

    /// The edges from `source` to `target` were read. Any other pair of nodes read this way
    /// counts as read too.
    pub fn between(&mut self, source: &str, target: &str) {
        self.mark(source, BETWEEN);
        self.mark(target, BETWEEN);
    }

    /// The answer depends on every row of the graph.
    pub fn all(&mut self) {
        self.everything = true;
    }

    fn has(&self, id: &str, part: u8) -> bool {
        self.nodes.get(id).is_some_and(|parts| parts & part != 0)
    }

    /// Whether anything of it may be another after `written`.
    pub fn changed_by(&self, written: &RowsWritten) -> bool {
        if written.is_empty() {
            return false;
        }
        self.everything
            || written.everything
            || written.nodes.iter().any(|id| self.has(id, CONTENT))
            || written.edges.iter().any(|(source, target)| {
                self.has(source, LEAVING)
                    || self.has(target, ENTERING)
                    || (self.has(source, BETWEEN) && self.has(target, BETWEEN))
            })
    }
}

/// The rows a list of operations writes.
#[derive(Clone, Debug, Default)]
pub struct RowsWritten {
    nodes: HashSet<String>,
    edges: HashSet<(String, String)>,
    everything: bool,
}

impl RowsWritten {
    /// Add the rows `operations` write. Any but an added row and a removed edge, such as a
    /// removed node, which takes its edges with it, counts as a write of every row.
    pub fn add(&mut self, operations: &[Method]) {
        for operation in operations {
            match operation {
                Method::AddNode { node_id, .. } => {
                    self.nodes.insert(node_id.clone());
                }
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
                    self.edges.insert((source_id.clone(), target_id.clone()));
                }
                _ => self.everything = true,
            }
        }
    }

    /// Add the rows another writer committed.
    pub fn add_committed(&mut self, rows: &WrittenRows) {
        self.nodes.extend(rows.nodes.iter().cloned());
        self.edges.extend(rows.edges.iter().cloned());
        self.everything |= rows.cascades;
    }

    /// Whether it counts as a write of every row.
    pub fn is_everything(&self) -> bool {
        self.everything
    }

    /// Whether nothing was written.
    pub fn is_empty(&self) -> bool {
        !self.everything && self.nodes.is_empty() && self.edges.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn node(id: &str) -> Method {
        Method::AddNode {
            node_id: id.into(),
            properties_msgpack: Vec::new(),
        }
    }

    fn edge(source: &str, target: &str) -> Method {
        Method::AddEdge {
            source_id: source.into(),
            target_id: target.into(),
            properties_msgpack: Vec::new(),
        }
    }

    // spec: MEDULLA-TYPED-PACKS-R106.13
    #[test]
    fn a_read_is_changed_by_a_write_of_the_same_part_of_a_row() {
        type Read = fn(&mut RowsRead);
        let removed = |id: &str| Method::RemoveNode { node_id: id.into() };
        let cut = Method::RemoveEdge {
            source_id: "a".into(),
            target_id: "hub".into(),
            relationship: None,
        };
        let cases: [(&str, Read, Vec<Method>, bool); 13] = [
            ("nothing written", |read| read.all(), vec![], false),
            (
                "another node",
                |read| read.content("b"),
                vec![node("a")],
                false,
            ),
            ("a node", |read| read.content("a"), vec![node("a")], true),
            (
                "an absent node",
                |read| read.leaving("a"),
                vec![node("a")],
                true,
            ),
            ("a label", |read| read.all(), vec![node("a")], true),
            (
                "a removed node",
                |read| read.content("b"),
                vec![removed("a")],
                true,
            ),
            (
                "a node others point to",
                |read| read.leaving("hub"),
                vec![edge("a", "hub")],
                false,
            ),
            (
                "its content",
                |read| read.content("hub"),
                vec![edge("a", "hub")],
                false,
            ),
            (
                "who points to it",
                |read| read.entering("hub"),
                vec![edge("a", "hub")],
                true,
            ),
            (
                "a removed edge",
                |read| read.entering("hub"),
                vec![cut],
                true,
            ),
            (
                "where it points",
                |read| read.leaving("a"),
                vec![edge("a", "hub")],
                true,
            ),
            (
                "one edge",
                |read| read.between("a", "hub"),
                vec![edge("a", "hub")],
                true,
            ),
            (
                "the edge back",
                |read| read.between("a", "hub"),
                vec![edge("a", "b")],
                false,
            ),
        ];
        for (case, read, operations, changed) in cases {
            let (mut seen, mut written) = (RowsRead::default(), RowsWritten::default());
            read(&mut seen);
            written.add(&operations);
            assert_eq!(seen.changed_by(&written), changed, "{case}");
        }
    }
}
