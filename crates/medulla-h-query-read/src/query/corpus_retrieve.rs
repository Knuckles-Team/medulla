//! `Method::CorpusRetrieve` (MEDULLA-FEDERATED-QUERY-R653.3): grep, entity,
//! session and lineage reads over the caller's row-projected core.
//!
//! The handler only fills a [`CorpusView`] from the projected core and calls
//! `medulla_plan::corpus_retrieval::dispatch`; every mode lives there once. The
//! entity mode walks with the one `expand_hops` of `medulla-graph-core`
//! (MEDULLA-FEDERATED-QUERY-R090.8). Rows the caller cannot read are not in the
//! projected core, so no mode reaches them. Nothing here writes.

use super::*;
use medulla_graph_core::graph::{edge_weight, expand_hops, HopScope};
use medulla_plan::corpus_retrieval::{
    dispatch, CorpusError, CorpusView, FactLink, TextNode, TurnRecord, WeightedNeighbour,
    LINEAGE_RELATIONSHIPS, SAME_AS,
};
use medulla_protocol_types::result_contract::query::CorpusRetrieve;
use medulla_types::corpus_retrieval::CorpusRequest;
use medulla_types::corpus_retrieval::{CorpusRequestError, LineageHop};
use std::cell::OnceCell;
use std::collections::BTreeMap;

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

/// The caller's projected core seen through the mode functions.
struct CoreView<'a> {
    core: &'a GraphCore,
    /// Asserted facts by their unordered endpoint pair, built on first use.
    facts: OnceCell<BTreeMap<(String, String), Vec<FactLink>>>,
}

impl<'a> CoreView<'a> {
    fn new(core: &'a GraphCore) -> Self {
        Self {
            core,
            facts: OnceCell::new(),
        }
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
        let knobs = medulla_server_api::knob_config::knobs();
        let fanout = usize::try_from(knobs.discover_hop_fanout).unwrap_or(usize::MAX);
        // `owl:sameAs` costs no hop: every linked mention is a seed of the one walk.
        let closure = same_as_closure(self.core, entity);
        let seeds: Vec<(String, f32)> = closure.iter().map(|(id, _)| (id.clone(), 1.0)).collect();
        let hits = expand_hops(
            self.core,
            &seeds,
            hops,
            fanout,
            knobs.discover_hop_decay,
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
}

fn refusal(error: CorpusError) -> String {
    match error {
        CorpusError::Request(CorpusRequestError::LimitOutOfRange(limit)) => {
            format!("INVALID_ARGUMENT: limit {limit} is outside [1, 500]")
        }
        CorpusError::Request(CorpusRequestError::PassageLimitOutOfRange(limit)) => {
            format!("INVALID_ARGUMENT: passage_limit {limit} is outside [0, 100]")
        }
        CorpusError::Request(CorpusRequestError::PatternTooLong(len)) => {
            format!("CORPUS_REGEX_TOO_COMPLEX: pattern is {len} bytes; the limit is 1024")
        }
        CorpusError::MissingArgument(field) => {
            format!("INVALID_ARGUMENT: this mode needs `{field}`")
        }
        CorpusError::RegexTooComplex(detail) => format!("CORPUS_REGEX_TOO_COMPLEX: {detail}"),
        CorpusError::ScopeDenied(what) => {
            format!("CORPUS_SCOPE_DENIED: {what} is not readable by the caller")
        }
        CorpusError::LineageTooDeep { depth } => {
            format!("CORPUS_LINEAGE_TOO_DEEP: sources remain past the {depth}-hop limit")
        }
    }
}

/// The row-level projection every corpus mode reads through: the handler's
/// core is the caller's projected core, so the evidence names that projection.
const VISIBILITY_FILTER: &str = "caller-row-projection";

/// Serve one `CorpusRetrieve`.
pub async fn handle_corpus_retrieve(ctx: &QueryHandlerCtx<'_>, request: CorpusRequest) -> Response {
    let req_id = ctx.req_id;
    let core = Arc::clone(ctx.core);
    let depth = u32::try_from(medulla_server_api::knob_config::knobs().retrieval_lineage_depth)
        .unwrap_or(u32::MAX);
    let outcome = compute_off_lock(req_id, move || {
        dispatch(&request, &CoreView::new(&core), depth)
    })
    .await;
    match outcome {
        Err(response) => response,
        Ok(Err(error)) => Response::err(req_id, refusal(error)),
        Ok(Ok(mut result)) => {
            if let Some(evidence) = result.evidence.as_mut() {
                evidence.visibility_filter = VISIBILITY_FILTER.to_string();
            }
            served_response::<CorpusRetrieve>(
                req_id,
                Ok(Ok(result)),
                "CorpusRetrieve",
                #[cfg(feature = "result-cache")]
                ctx.core,
                #[cfg(feature = "result-cache")]
                None,
            )
        }
    }
}
