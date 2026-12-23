//! The rows of a graph as a check reads them: by id, by neighbour and by label.
//!
//! A write is checked against the few rows it names and reaches. A reader that takes them
//! through this trait can be given the graph itself, or the part of it one caller sees, judged
//! row by row, without a copy of the graph.

use std::sync::Arc;

use super::GraphCore;

/// The rows of one graph.
pub trait GraphRows {
    /// Whether the graph has the node.
    fn has_node(&self, id: &str) -> bool;
    /// The stored content of a node.
    fn node_properties(&self, id: &str) -> Option<Vec<u8>>;
    /// The nodes an edge from `id` leads to; none for an absent node.
    fn successors(&self, id: &str) -> Vec<String>;
    /// The nodes an edge to `id` comes from; none for an absent node.
    fn predecessors(&self, id: &str) -> Vec<String>;
    /// The content of every edge from `source` to `target`.
    fn edge_properties(&self, source: &str, target: &str) -> Vec<Vec<u8>>;
    /// Every node of a label.
    fn nodes_by_label(&self, label: &str) -> Vec<(String, Vec<u8>)>;
}

impl GraphRows for GraphCore {
    fn has_node(&self, id: &str) -> bool {
        GraphCore::has_node(self, id)
    }

    fn node_properties(&self, id: &str) -> Option<Vec<u8>> {
        self.get_node_properties(id)
    }

    fn successors(&self, id: &str) -> Vec<String> {
        self.get_successors(id).unwrap_or_default()
    }

    fn predecessors(&self, id: &str) -> Vec<String> {
        self.get_predecessors(id).unwrap_or_default()
    }

    fn edge_properties(&self, source: &str, target: &str) -> Vec<Vec<u8>> {
        self.get_edge_properties(source, target)
    }

    fn nodes_by_label(&self, label: &str) -> Vec<(String, Vec<u8>)> {
        self.get_nodes_by_label(label, 0)
    }
}

impl GraphRows for Arc<GraphCore> {
    fn has_node(&self, id: &str) -> bool {
        GraphCore::has_node(self, id)
    }

    fn node_properties(&self, id: &str) -> Option<Vec<u8>> {
        self.as_ref().node_properties(id)
    }

    fn successors(&self, id: &str) -> Vec<String> {
        self.as_ref().successors(id)
    }

    fn predecessors(&self, id: &str) -> Vec<String> {
        self.as_ref().predecessors(id)
    }

    fn edge_properties(&self, source: &str, target: &str) -> Vec<Vec<u8>> {
        GraphRows::edge_properties(self.as_ref(), source, target)
    }

    fn nodes_by_label(&self, label: &str) -> Vec<(String, Vec<u8>)> {
        self.as_ref().nodes_by_label(label)
    }
}
