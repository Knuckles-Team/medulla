//! Where a view states a predicate (MEDULLA-FEDERATED-QUERY-R768.2).
//!
//! A view does not change, so the index is built with its first question and kept with it. It
//! names the stored relation and property keys and not predicates: which predicate a key projects
//! to is decided by the projection of each query.

use std::collections::HashMap;
use std::sync::Arc;

use medulla_graph_core::graph::GraphView;
use medulla_types::msgpack::{decode_edge_relationship, decode_property_value};

use super::{literal_cells, stated_links, stated_types};

/// A relation between two nodes; `copies` is how often the view holds it.
pub(super) struct Edge {
    pub(super) subject: u32,
    pub(super) object: u32,
    pub(super) copies: u32,
}

#[derive(Default)]
pub(super) struct TripleIndex {
    ids: Vec<String>,
    edges: HashMap<String, Vec<Edge>>,
    literals: HashMap<String, Vec<u32>>,
    types: HashMap<String, Vec<u32>>,
    links: HashMap<String, Vec<(u32, String)>>,
}

impl TripleIndex {
    /// The index of `view`, built by its first caller.
    pub(super) fn of(view: &GraphView) -> Arc<Self> {
        let kept = view
            .triple_index_memo
            .get_or_init(|| Arc::new(Self::build(view)));
        Arc::clone(kept)
            .downcast::<Self>()
            .unwrap_or_else(|_| Arc::new(Self::build(view)))
    }

    fn build(view: &GraphView) -> Self {
        let mut index = Self::default();
        let mut numbers: HashMap<&str, u32> = HashMap::with_capacity(view.node_properties.len());
        let mut keys: Vec<String> = Vec::new();
        for (id, blob) in &view.node_properties {
            let Ok(serde_json::Value::Object(node)) = decode_property_value(blob) else {
                continue;
            };
            let number = index.number(&mut numbers, id);
            keys.clear();
            for (key, _) in literal_cells(&node) {
                if !keys.iter().any(|held| held == key) {
                    keys.push(key.to_string());
                    entry(&mut index.literals, key).push(number);
                }
            }
            for class in stated_types(&node) {
                entry(&mut index.types, class).push(number);
            }
            for (predicate, object) in stated_links(&node) {
                entry(&mut index.links, predicate).push((number, object.to_string()));
            }
        }
        for ((subject, object), blobs) in &view.edge_properties {
            let mut held: Vec<(String, u32)> = Vec::new();
            for relation in blobs
                .iter()
                .filter_map(|blob| decode_edge_relationship(blob))
            {
                match held.iter_mut().find(|(name, _)| *name == relation) {
                    Some((_, copies)) => *copies += 1,
                    None => held.push((relation, 1)),
                }
            }
            if held.is_empty() {
                continue;
            }
            let subject = index.number(&mut numbers, subject);
            let object = index.number(&mut numbers, object);
            for (relation, copies) in held {
                index.edges.entry(relation).or_default().push(Edge {
                    subject,
                    object,
                    copies,
                });
            }
        }
        index
    }

    fn number<'v>(&mut self, numbers: &mut HashMap<&'v str, u32>, id: &'v str) -> u32 {
        *numbers.entry(id).or_insert_with(|| {
            self.ids.push(id.to_string());
            (self.ids.len() - 1) as u32
        })
    }

    pub(super) fn id(&self, number: u32) -> &str {
        &self.ids[number as usize]
    }

    /// The edges by their stored relation.
    pub(super) fn edges(&self) -> impl Iterator<Item = (&str, &[Edge])> {
        self.edges
            .iter()
            .map(|(name, edges)| (name.as_str(), edges.as_slice()))
    }

    /// The nodes with a literal, by its stored key.
    pub(super) fn literals(&self) -> impl Iterator<Item = (&str, &[u32])> {
        self.literals
            .iter()
            .map(|(key, nodes)| (key.as_str(), nodes.as_slice()))
    }

    /// The nodes by each class their row states, in the stored form.
    pub(super) fn types(&self) -> impl Iterator<Item = (&str, &[u32])> {
        self.types
            .iter()
            .map(|(class, nodes)| (class.as_str(), nodes.as_slice()))
    }

    /// The entailed links by their stored predicate: the node and the stored id of the object.
    pub(super) fn links(&self) -> impl Iterator<Item = (&str, &[(u32, String)])> {
        self.links
            .iter()
            .map(|(predicate, links)| (predicate.as_str(), links.as_slice()))
    }
}

fn entry<'m, T: Default>(map: &'m mut HashMap<String, T>, key: &str) -> &'m mut T {
    if !map.contains_key(key) {
        map.insert(key.to_string(), T::default());
    }
    map.get_mut(key).expect("inserted above")
}

#[cfg(test)]
mod tests;
