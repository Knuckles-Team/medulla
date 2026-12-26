//! The caller's projected core seen through [`CorpusView`]
//! (MEDULLA-FEDERATED-QUERY-R653.3, R653.8, R653.11).
//!
//! The served handler builds one [`CoreView`] over the row-projected core of the caller and
//! calls `dispatch`; the bench builds the same view over a large generated graph. The entity
//! walk is the one `expand_hops` of `medulla-graph-core` (MEDULLA-FEDERATED-QUERY-R090.8) and
//! the seeds of a question are the one hybrid ranking of `medulla_retrieval::candidate_rank`.
//! Nothing here writes.

use std::cell::{OnceCell, RefCell};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use medulla_graph_core::graph::{edge_weight, expand_hops, GraphCore, HopScope};
use medulla_method_contract::corpus_retrieval::LineageHop;
use medulla_retrieval::candidate_rank::rank_blended;

use super::corpus_retrieval::{
    CorpusView, FactLink, RankedSeeds, TextNode, TurnRecord, WeightedNeighbour,
    LINEAGE_RELATIONSHIPS, SAME_AS,
};

/// How the entity walk expands, from the server knobs.
#[derive(Debug, Clone, Copy)]
pub struct WalkParams {
    /// Neighbours kept per node and hop.
    pub fanout: usize,
    /// Score decay per hop.
    pub decay: f64,
}

/// Node type of a stored fact provenance (MEDULLA-INGEST-WORKER-R921.4).
const FACT_PROVENANCE: &str = "FactProvenance";
/// The relationship of the edge from an atom to its claim (MEDULLA-INGEST-WORKER-R701.3).
const ATOM_OF: &str = "atom_of";

/// Node type of one ingested transcript turn.
const TRANSCRIPT_TURN: &str = "TranscriptTurn";
/// Most nodes one entity walk returns before the request `limit` applies.
const WALK_CAP: usize = 10_000;

fn object_of(core: &GraphCore, id: &str) -> Option<serde_json::Map<String, serde_json::Value>> {
    let blob = core.get_node_properties(id)?;
    Some(medulla_types::msgpack::decode_property_object(&blob).unwrap_or_default())
}

fn str_of(object: &serde_json::Map<String, serde_json::Value>, key: &str) -> String {
    object
        .get(key)
        .and_then(serde_json::Value::as_str)
        .unwrap_or("")
        .to_string()
}

fn node_type(object: &serde_json::Map<String, serde_json::Value>) -> String {
    match str_of(object, "type") {
        t if t.is_empty() => str_of(object, "node_type"),
        t => t,
    }
}

/// The relationship names of the edges from `from` to `to`.
fn relationships(core: &GraphCore, from: &str, to: &str) -> Vec<String> {
    core.get_edge_properties(from, to)
        .iter()
        .filter_map(|blob| {
            let object = medulla_types::msgpack::decode_property_object(blob).unwrap_or_default();
            ["relationship", "type", "edge_type"]
                .iter()
                .map(|key| str_of(&object, key))
                .find(|v| !v.is_empty())
        })
        .collect()
}

/// The nodes joined to `node` by an `owl:sameAs` edge, either direction, in id order.
fn same_as_of(core: &GraphCore, node: &str) -> Vec<String> {
    let mut linked: Vec<String> = core
        .get_neighbors(node)
        .unwrap_or_default()
        .into_iter()
        .filter(|other| {
            relationships(core, node, other)
                .iter()
                .chain(relationships(core, other, node).iter())
                .any(|name| name == SAME_AS)
        })
        .collect();
    linked.sort();
    linked
}

/// `entity` and every node linked to it over `owl:sameAs`, each with its path from `entity`.
fn same_as_closure(core: &GraphCore, entity: &str) -> Vec<(String, Vec<String>)> {
    let mut seen = BTreeMap::from([(entity.to_string(), vec![entity.to_string()])]);
    let mut order = vec![entity.to_string()];
    let mut next = 0;
    while let Some(node) = order.get(next).cloned() {
        next += 1;
        let path = seen.get(&node).cloned().unwrap_or_default();
        for other in same_as_of(core, &node) {
            if !seen.contains_key(&other) {
                let mut longer = path.clone();
                longer.push(other.clone());
                seen.insert(other.clone(), longer);
                order.push(other);
            }
        }
    }
    order
        .into_iter()
        .filter_map(|id| seen.remove(&id).map(|path| (id, path)))
        .collect()
}

/// Reads the bytes of a stored blob, such as the document store of the handler.
pub trait DocumentReader: Send + Sync {
    /// The whole blob named by `blob_ref`, or why it cannot be read.
    fn read(&self, blob_ref: &str) -> Result<Vec<u8>, String>;
}

/// Turns a question into a query vector, as the one text embedder `Discover` binds does.
pub type QueryEmbedder = Arc<dyn Fn(&str) -> Result<Vec<f32>, String> + Send + Sync>;

/// The caller's projected core seen through the mode functions.
pub struct CoreView<'a> {
    core: &'a GraphCore,
    walk: WalkParams,
    documents: Option<Arc<dyn DocumentReader>>,
    embedder: Option<QueryEmbedder>,
    /// Document text by document id, read once per request.
    texts: RefCell<BTreeMap<String, Result<Arc<str>, String>>>,
    /// Asserted facts by their unordered endpoint pair, built on first use.
    facts: OnceCell<BTreeMap<(String, String), Vec<FactLink>>>,
}

impl<'a> CoreView<'a> {
    /// A view over `core`, walking as `walk` says.
    pub fn new(core: &'a GraphCore, walk: WalkParams) -> Self {
        Self {
            core,
            walk,
            documents: None,
            embedder: None,
            texts: RefCell::new(BTreeMap::new()),
            facts: OnceCell::new(),
        }
    }

    /// Read blob-backed documents through `documents`.
    #[must_use]
    pub fn with_documents(mut self, documents: Option<Arc<dyn DocumentReader>>) -> Self {
        self.documents = documents;
        self
    }

    /// Rank questions with a dense arm through `embedder`, when one is bound.
    #[must_use]
    pub fn with_embedder(mut self, embedder: Option<QueryEmbedder>) -> Self {
        self.embedder = embedder;
        self
    }

    fn read_document(&self, document_id: &str) -> Result<Arc<str>, String> {
        let object = object_of(self.core, document_id)
            .ok_or_else(|| "the document is not in the caller's core".to_string())?;
        if let Some(text) = ["body", "text"]
            .iter()
            .map(|key| str_of(&object, key))
            .find(|text| !text.is_empty())
        {
            return Ok(Arc::from(text));
        }
        let blob_ref = str_of(&object, "blob_ref");
        if blob_ref.is_empty() {
            return Err("the document holds no text and no blob".to_string());
        }
        let reader = self
            .documents
            .as_ref()
            .ok_or_else(|| "no document store is attached".to_string())?;
        let bytes = reader.read(&blob_ref)?;
        Ok(Arc::from(String::from_utf8_lossy(&bytes).as_ref()))
    }

    fn fact_index(&self) -> &BTreeMap<(String, String), Vec<FactLink>> {
        self.facts.get_or_init(|| {
            let mut index: BTreeMap<(String, String), Vec<FactLink>> = BTreeMap::new();
            for (_, blob) in self.core.get_nodes_by_label(FACT_PROVENANCE, 0) {
                let Ok(node) = medulla_types::msgpack::decode_property_object(&blob) else {
                    continue;
                };
                let claim_ids: Vec<String> = node
                    .get("claim_ids")
                    .and_then(serde_json::Value::as_array)
                    .into_iter()
                    .flatten()
                    .filter_map(|id| id.as_str().map(str::to_string))
                    .collect();
                let (subject, object) = (str_of(&node, "subject"), str_of(&node, "object"));
                if claim_ids.is_empty() || subject.is_empty() || object.is_empty() {
                    continue;
                }
                let key = if subject <= object {
                    (subject, object)
                } else {
                    (object, subject)
                };
                index.entry(key).or_default().push(FactLink {
                    claim_ids,
                    confidence: node
                        .get("confidence")
                        .and_then(serde_json::Value::as_f64)
                        .unwrap_or(1.0),
                });
            }
            index
        })
    }
}

impl CorpusView for CoreView<'_> {
    fn text_nodes(&self, label: Option<&str>) -> Vec<TextNode> {
        let mut ids = self.core.node_ids();
        ids.sort();
        ids.into_iter()
            .filter_map(|id| {
                let object = object_of(self.core, &id)?;
                if label.is_some_and(|l| node_type(&object) != l) {
                    return None;
                }
                let mut fields: Vec<(String, String)> = object
                    .iter()
                    .filter_map(|(k, v)| Some((k.clone(), v.as_str()?.to_string())))
                    .collect();
                fields.sort();
                Some(TextNode {
                    node_id: id,
                    fields,
                })
            })
            .collect()
    }

    fn neighbours(&self, entity: &str, hops: u32) -> Vec<WeightedNeighbour> {
        // `owl:sameAs` costs no hop: every linked mention is a seed of the one walk.
        let closure = same_as_closure(self.core, entity);
        let seeds: Vec<(String, f32)> = closure.iter().map(|(id, _)| (id.clone(), 1.0)).collect();
        let hits = expand_hops(
            self.core,
            &seeds,
            hops,
            self.walk.fanout,
            self.walk.decay,
            WALK_CAP,
            &HopScope::unrestricted(),
        );
        let seed_path: BTreeMap<&str, &Vec<String>> = closure
            .iter()
            .map(|(id, path)| (id.as_str(), path))
            .collect();
        let mut reached: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for (id, path) in &closure {
            if id != entity {
                reached.insert(id.clone(), path.clone());
            }
        }
        for hit in hits {
            if seed_path.contains_key(hit.id.as_str()) {
                continue;
            }
            let mut via: Vec<String> = hit
                .path
                .first()
                .and_then(|root| seed_path.get(root.as_str()))
                .map(|path| path[..path.len() - 1].to_vec())
                .unwrap_or_default();
            via.extend(hit.path);
            reached.insert(hit.id, via);
        }
        // A node reached by the walk brings its own linked mentions at the same depth.
        let mut linked: Vec<(String, Vec<String>)> = Vec::new();
        for (id, via) in &reached {
            for other in same_as_of(self.core, id) {
                if other != entity && !reached.contains_key(&other) {
                    let mut longer = via.clone();
                    longer.push(other.clone());
                    linked.push((other, longer));
                }
            }
        }
        for (id, via) in linked {
            reached.entry(id).or_insert(via);
        }
        reached
            .into_iter()
            .map(|(id, via)| {
                let parent = via
                    .len()
                    .checked_sub(2)
                    .and_then(|i| via.get(i))
                    .map_or(entity, String::as_str);
                let mut names = relationships(self.core, parent, &id);
                names.extend(relationships(self.core, &id, parent));
                WeightedNeighbour {
                    relationship: names.into_iter().next().unwrap_or_default(),
                    weight: edge_weight(self.core, parent, &id),
                    node_id: id,
                    via,
                }
            })
            .collect()
    }

    fn session_turns(&self, session_id: &str) -> Vec<TurnRecord> {
        self.core
            .node_ids()
            .into_iter()
            .filter_map(|id| {
                let object = object_of(self.core, &id)?;
                if node_type(&object) != TRANSCRIPT_TURN
                    || str_of(&object, "session_id") != session_id
                {
                    return None;
                }
                let text = match str_of(&object, "content") {
                    t if t.is_empty() => str_of(&object, "text"),
                    t => t,
                };
                Some(TurnRecord {
                    session_id: session_id.to_string(),
                    ordinal: object
                        .get("ordinal")
                        .and_then(serde_json::Value::as_u64)
                        .and_then(|o| u32::try_from(o).ok())?,
                    role: str_of(&object, "role"),
                    text,
                })
            })
            .collect()
    }

    fn contains(&self, node_id: &str) -> bool {
        self.core.get_node_properties(node_id).is_some()
    }

    fn sources(&self, node_id: &str) -> Vec<LineageHop> {
        let mut out = Vec::new();
        for (from, neighbours) in self.core.get_neighbors_batch(vec![node_id.to_string()]) {
            for to in neighbours {
                for relationship in relationships(self.core, &from, &to) {
                    if LINEAGE_RELATIONSHIPS.contains(&relationship.as_str()) {
                        out.push(LineageHop {
                            node_id: to.clone(),
                            relationship,
                        });
                    }
                }
            }
        }
        out
    }

    fn fact_links(&self, from: &str, to: &str) -> Vec<FactLink> {
        let key = if from <= to {
            (from.to_string(), to.to_string())
        } else {
            (to.to_string(), from.to_string())
        };
        self.fact_index().get(&key).cloned().unwrap_or_default()
    }

    fn claim_atoms(&self, claim_id: &str) -> Vec<String> {
        let mut atoms: Vec<String> = self
            .core
            .get_predecessors(claim_id)
            .unwrap_or_default()
            .into_iter()
            .filter(|atom| {
                relationships(self.core, atom, claim_id)
                    .iter()
                    .any(|name| name == ATOM_OF)
            })
            .collect();
        atoms.sort();
        atoms
    }

    fn node_properties(&self, node_id: &str) -> Option<serde_json::Map<String, serde_json::Value>> {
        object_of(self.core, node_id)
    }

    fn document_text(&self, document_id: &str) -> Result<String, String> {
        let cached = self.texts.borrow().get(document_id).cloned();
        let text = match cached {
            Some(text) => text,
            None => {
                let text = self.read_document(document_id);
                self.texts
                    .borrow_mut()
                    .insert(document_id.to_string(), text.clone());
                text
            }
        };
        text.map(|text| text.to_string())
    }

    fn ranked_seeds(&self, pattern: &str, n: usize) -> RankedSeeds {
        // Only a node that holds an asserted fact can seed a passage walk.
        let holders: BTreeSet<String> = self
            .fact_index()
            .keys()
            .flat_map(|(a, b)| [a.clone(), b.clone()])
            .filter(|id| self.core.get_node_properties(id).is_some())
            .collect();
        let keywords: Vec<String> = pattern.split_whitespace().map(str::to_string).collect();
        // The dense arm needs vectors in the index and an embedder to place the question in
        // their space; without either, the vector generator is reported unavailable and the
        // keyword arm ranks alone.
        let embedding = if self.core.semantic_store.read().is_empty() {
            None
        } else {
            self.embedder
                .as_ref()
                .and_then(|embed| embed(pattern).ok())
                .filter(|vector| !vector.is_empty())
        };
        let unavailable = if embedding.is_some() {
            Vec::new()
        } else {
            vec!["vector".to_string()]
        };
        let seeds = rank_blended(
            self.core,
            &keywords,
            embedding.as_deref().unwrap_or(&[]),
            n,
            Some(&holders),
        )
        .into_iter()
        .map(|(id, _)| id)
        .collect();
        RankedSeeds { seeds, unavailable }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Store(BTreeMap<String, Vec<u8>>);

    impl DocumentReader for Store {
        fn read(&self, blob_ref: &str) -> Result<Vec<u8>, String> {
            self.0
                .get(blob_ref)
                .cloned()
                .ok_or_else(|| "unknown blob digest".to_string())
        }
    }

    fn core_with(nodes: &[(&str, serde_json::Value)]) -> GraphCore {
        let core = GraphCore::new();
        for (id, props) in nodes {
            core.add_node(
                (*id).to_string(),
                rmp_serde::to_vec_named(props).expect("encodes"),
            );
        }
        core
    }

    const WALK: WalkParams = WalkParams {
        fanout: 8,
        decay: 0.5,
    };

    // spec: MEDULLA-FEDERATED-QUERY-R653.12
    #[test]
    fn blob_backed_documents_read_through_the_store_or_refuse() {
        let core = core_with(&[
            (
                "inline",
                serde_json::json!({"type": "Document", "body": "in the node"}),
            ),
            (
                "stored",
                serde_json::json!({"type": "Document", "blob_ref": "d1"}),
            ),
            (
                "lost",
                serde_json::json!({"type": "Document", "blob_ref": "gone"}),
            ),
            ("empty", serde_json::json!({"type": "Document"})),
        ]);
        let store: Arc<dyn DocumentReader> = Arc::new(Store(BTreeMap::from([(
            "d1".to_string(),
            "from the blob".as_bytes().to_vec(),
        )])));
        let view = CoreView::new(&core, WALK).with_documents(Some(store));
        assert_eq!(view.document_text("inline").unwrap(), "in the node");
        assert_eq!(view.document_text("stored").unwrap(), "from the blob");
        assert_eq!(
            view.document_text("lost").unwrap_err(),
            "unknown blob digest"
        );
        assert!(view.document_text("empty").is_err());
        assert!(view.document_text("absent").is_err());

        // Without a store a blob-backed document is unreadable, never an empty string.
        let bare = CoreView::new(&core, WALK);
        assert_eq!(
            bare.document_text("stored").unwrap_err(),
            "no document store is attached"
        );
    }

    // spec: MEDULLA-FEDERATED-QUERY-R653.12
    #[test]
    fn an_empty_semantic_index_reports_the_vector_generator_unavailable() {
        let core = core_with(&[
            ("darcy", serde_json::json!({"type": "Man", "name": "Darcy"})),
            (
                "bingley",
                serde_json::json!({"type": "Man", "name": "Bingley"}),
            ),
            (
                "fact_provenance:1",
                serde_json::json!({
                    "type": "FactProvenance", "subject": "darcy", "object": "bingley",
                    "claim_ids": ["candidate_claim:1"], "confidence": 0.8,
                }),
            ),
        ]);
        let embedder: QueryEmbedder = Arc::new(|_| Ok(vec![1.0, 0.0]));
        let view = CoreView::new(&core, WALK).with_embedder(Some(embedder));
        let ranked = view.ranked_seeds("Darcy", 5);
        assert_eq!(ranked.seeds, vec!["darcy".to_string()]);
        assert_eq!(ranked.unavailable, vec!["vector".to_string()]);
    }
}
