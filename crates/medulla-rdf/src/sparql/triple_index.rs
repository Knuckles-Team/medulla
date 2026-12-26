//! Where a view states a predicate (MEDULLA-FEDERATED-QUERY-R768.2).
//!
//! A view does not change, so the index is built with its first question and kept with it. It
//! names the stored relation and property keys and not predicates: which predicate a key projects
//! to is decided by the projection of each query.

use std::collections::HashMap;
use std::sync::Arc;

use medulla_graph_core::graph::GraphView;
use medulla_resource::side_by_side::side_by_side;
use medulla_types::msgpack::{decode_edge_relationship, decode_property_value};

use super::{literal_cells, stated_links, stated_types};

/// How many rows one thread decodes at a time.
const DECODED_TOGETHER: usize = 1_024;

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

    /// The rows are decoded side by side in parts, and the parts are put together in their order
    /// (MEDULLA-TYPED-PACKS-R106.34).
    fn build(view: &GraphView) -> Self {
        let mut index = Self::default();
        let nodes: Vec<_> = view.node_properties.iter().collect();
        let parts: Vec<_> = nodes.chunks(DECODED_TOGETHER).collect();
        for part in side_by_side(&parts, |part| {
            let mut own = Self::default();
            for (id, blob) in *part {
                own.add_node(id, blob);
            }
            own
        }) {
            index.append(part);
        }
        let mut numbers: HashMap<String, u32> = index.ids.iter().cloned().zip(0..).collect();

        let edges: Vec<_> = view.edge_properties.iter().collect();
        let parts: Vec<_> = edges.chunks(DECODED_TOGETHER).collect();
        let decoded = side_by_side(&parts, |part| {
            let ends = |((subject, object), _): &(&(String, String), _)| {
                (numbers.get(subject).copied(), numbers.get(object).copied())
            };
            let mut own = Self::default();
            let mut open = Vec::new();
            for edge in *part {
                match ends(edge) {
                    (Some(subject), Some(object)) => own.add_edge(subject, object, edge.1),
                    _ => open.push(*edge),
                }
            }
            (own, open)
        });
        // An end without a readable row of its own has a number all the same.
        for (part, open) in decoded {
            index.append(part);
            for ((subject, object), blobs) in open {
                let subject = index.number(&mut numbers, subject);
                let object = index.number(&mut numbers, object);
                index.add_edge(subject, object, blobs);
            }
        }
        index
    }

    fn add_node(&mut self, id: &str, blob: &[u8]) {
        let Ok(serde_json::Value::Object(node)) = decode_property_value(blob) else {
            return;
        };
        let number = self.ids.len() as u32;
        self.ids.push(id.to_string());
        let mut keys: Vec<String> = Vec::new();
        for (key, _) in literal_cells(&node) {
            if !keys.iter().any(|held| held == key) {
                keys.push(key.to_string());
                entry(&mut self.literals, key).push(number);
            }
        }
        for class in stated_types(&node) {
            entry(&mut self.types, class).push(number);
        }
        for (predicate, object) in stated_links(&node) {
            entry(&mut self.links, predicate).push((number, object.to_string()));
        }
    }

    fn add_edge<B: AsRef<Vec<u8>>>(&mut self, subject: u32, object: u32, blobs: &[B]) {
        let mut held: Vec<(String, u32)> = Vec::new();
        for relation in blobs
            .iter()
            .filter_map(|blob| decode_edge_relationship(blob.as_ref()))
        {
            match held.iter_mut().find(|(name, _)| *name == relation) {
                Some((_, copies)) => *copies += 1,
                None => held.push((relation, 1)),
            }
        }
        for (relation, copies) in held {
            self.edges.entry(relation).or_default().push(Edge {
                subject,
                object,
                copies,
            });
        }
    }

    /// Add what `part` holds. The nodes it numbered itself get the next numbers here; its edges
    /// have the numbers of the whole already.
    fn append(&mut self, part: Self) {
        let first = self.ids.len() as u32;
        self.ids.extend(part.ids);
        for (key, nodes) in part.literals {
            let own = self.literals.entry(key).or_default();
            own.extend(nodes.into_iter().map(|node| first + node));
        }
        for (class, nodes) in part.types {
            let own = self.types.entry(class).or_default();
            own.extend(nodes.into_iter().map(|node| first + node));
        }
        for (predicate, links) in part.links {
            let own = self.links.entry(predicate).or_default();
            own.extend(links.into_iter().map(|(node, to)| (first + node, to)));
        }
        for (relation, edges) in part.edges {
            self.edges.entry(relation).or_default().extend(edges);
        }
    }

    fn number(&mut self, numbers: &mut HashMap<String, u32>, id: &str) -> u32 {
        if let Some(number) = numbers.get(id) {
            return *number;
        }
        let number = self.ids.len() as u32;
        self.ids.push(id.to_string());
        numbers.insert(id.to_string(), number);
        number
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
