//! Corpus retrieval over the caller's projected core
//! (MEDULLA-FEDERATED-QUERY-R653.1 to R653.3, R653.8 to R653.10).
//!
//! One served `CorpusRetrieve` request selects a mode (grep, entity, session or
//! lineage) and returns typed rows. The wire types live in
//! `medulla_method_contract::corpus_retrieval` and are re-exported here; the mode functions
//! read the core only through [`CorpusView`], which the served handler fills from
//! the row-projected core of the caller, so no mode can reach a row the caller
//! may not read. Nothing here writes.
//!
//! The entity mode also returns the source passages that state each returned fact
//! (MEDULLA-FEDERATED-QUERY-R653.11) and marks the passages of derived text
//! (MEDULLA-INGEST-WORKER-R922.7).

use std::collections::{BTreeSet, VecDeque};

use medulla_decision_stats_records::decision::bm25;
use medulla_ingestion_types::knowledge_atom::AtomDerived;
use regex::RegexBuilder;

use medulla_method_contract::corpus_retrieval::*;

/// Largest snippet a hit carries, in bytes.
pub const SNIPPET_BYTES: usize = 200;
/// Compiled-program size limit of a grep pattern (1 MiB).
pub const REGEX_SIZE_LIMIT: usize = 1 << 20;
/// Lazy-DFA cache size limit of a grep pattern (2 MiB).
pub const REGEX_DFA_SIZE_LIMIT: usize = 2 << 20;
/// Hops the entity mode walks from the named entity.
pub const ENTITY_HOPS: u32 = 2;
/// Seeds of an entity question that names no entity (MEDULLA-FEDERATED-QUERY-R653.11).
pub const SEED_COUNT: usize = 5;
/// Relationships the lineage mode follows from an answer to its sources.
pub const LINEAGE_RELATIONSHIPS: [&str; 3] = ["DERIVED_FROM", "GENERATED_BY", "CITES"];

/// Why a corpus request could not run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CorpusError {
    /// The request is outside its bounds.
    Request(CorpusRequestError),
    /// The mode needs a field the request left out.
    MissingArgument(&'static str),
    /// The pattern does not compile within the size limits.
    RegexTooComplex(String),
    /// The entity or session is not in the caller's projected core
    /// (MEDULLA-FEDERATED-QUERY-R653.4). An absent and an unreadable row answer
    /// alike, so the refusal discloses nothing.
    ScopeDenied(String),
    /// The lineage walk has sources past the depth knob
    /// (MEDULLA-FEDERATED-QUERY-R653.4).
    LineageTooDeep { depth: u32 },
    /// The text of a document that states a returned fact could not be read, so its source
    /// span cannot be returned. The answer never falls back to the fact triple
    /// (MEDULLA-FEDERATED-QUERY-R653.4).
    DocumentUnreadable {
        /// The document node.
        document_id: String,
        /// Why it could not be read.
        reason: String,
    },
}

/// The seeds of one question and the candidate generators that could not run for it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RankedSeeds {
    /// The top hits of the hybrid ranking, best first.
    pub seeds: Vec<String>,
    /// Generators that were unavailable, such as `vector` when the semantic index is empty or
    /// no embedder is bound. The ranking went on with the others.
    pub unavailable: Vec<String>,
}

/// The text fields of one node, in field-name order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TextNode {
    pub node_id: String,
    pub fields: Vec<(String, String)>,
}

/// One transcript turn read from the core.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TurnRecord {
    pub session_id: String,
    pub ordinal: u32,
    pub role: String,
    pub text: String,
}

/// A node reached by the entity walk and the edge that reached it.
#[derive(Debug, Clone, PartialEq)]
pub struct WeightedNeighbour {
    pub node_id: String,
    pub relationship: String,
    pub weight: f64,
    /// The node ids from the seed entity to this node, both included. A hop over
    /// `owl:sameAs` is part of the path and costs no hop.
    pub via: Vec<String>,
}

/// The relationship of a link between two mentions of one entity.
pub const SAME_AS: &str = "owl:sameAs";

/// One asserted fact between two nodes, with the claims that state it
/// (a `FactProvenance` node, MEDULLA-INGEST-WORKER-R921.4).
#[derive(Debug, Clone, PartialEq)]
pub struct FactLink {
    pub claim_ids: Vec<String>,
    pub confidence: f64,
}

/// What the mode functions read of the caller's projected core.
pub trait CorpusView {
    /// Text nodes of `label` (all labels when `None`), any order.
    fn text_nodes(&self, label: Option<&str>) -> Vec<TextNode>;
    /// Nodes within `hops` of `entity`, the entity itself excluded; the one
    /// neighbour walk of `MEDULLA-FEDERATED-QUERY-R090.8`.
    fn neighbours(&self, entity: &str, hops: u32) -> Vec<WeightedNeighbour>;
    /// `TranscriptTurn` nodes of `session_id`, any order.
    fn session_turns(&self, session_id: &str) -> Vec<TurnRecord>;
    /// Whether `node_id` is a row of the caller's projected core.
    fn contains(&self, node_id: &str) -> bool;
    /// Edges leaving `node_id` over [`LINEAGE_RELATIONSHIPS`]; `node_id` of the
    /// hop is the target.
    fn sources(&self, node_id: &str) -> Vec<LineageHop>;
    /// The asserted facts that join `from` and `to`, in either direction.
    fn fact_links(&self, from: &str, to: &str) -> Vec<FactLink>;
    /// The atom nodes joined by an `atom_of` edge to the claim node `claim_id`
    /// (MEDULLA-INGEST-WORKER-R701.3).
    fn claim_atoms(&self, claim_id: &str) -> Vec<String>;
    /// The decoded properties of a node of the caller's projected core.
    fn node_properties(&self, node_id: &str) -> Option<serde_json::Map<String, serde_json::Value>>;
    /// The full text of the document node `document_id`: its inline `body`/`text`, else the
    /// blob its `blob_ref` names, read through the document store. `Err` names why it cannot
    /// be read; nothing stands in for it.
    fn document_text(&self, document_id: &str) -> Result<String, String>;
    /// The top `n` nodes of the one hybrid ranking of `pattern`
    /// (`medulla_retrieval::candidate_rank`), restricted to nodes that hold at least one
    /// asserted fact, dense arm included when the semantic index and an embedder allow it.
    fn ranked_seeds(&self, pattern: &str, n: usize) -> RankedSeeds;
}

fn floor_boundary(text: &str, mut at: usize) -> usize {
    at = at.min(text.len());
    while !text.is_char_boundary(at) {
        at -= 1;
    }
    at
}

/// At most [`SNIPPET_BYTES`] of `text`, starting a little before `start`.
fn snippet_around(text: &str, start: usize) -> String {
    let begin = floor_boundary(text, start.saturating_sub(40));
    let end = floor_boundary(text, (begin + SNIPPET_BYTES).min(text.len()));
    text[begin..end].to_string()
}

/// Every match of `pattern` in the text fields of `nodes`, in node id order,
/// stopping at `limit`. `line` counts from 1; `start` and `end` are byte
/// offsets inside that line.
pub fn grep_corpus(
    pattern: &str,
    nodes: &[TextNode],
    limit: usize,
) -> Result<Vec<GrepMatch>, CorpusError> {
    if pattern.len() > MAX_PATTERN_BYTES {
        return Err(CorpusError::RegexTooComplex(format!(
            "pattern is {} bytes; the limit is {MAX_PATTERN_BYTES}",
            pattern.len()
        )));
    }
    let regex = RegexBuilder::new(pattern)
        .size_limit(REGEX_SIZE_LIMIT)
        .dfa_size_limit(REGEX_DFA_SIZE_LIMIT)
        .build()
        .map_err(|e| CorpusError::RegexTooComplex(e.to_string()))?;
    let mut ordered: Vec<&TextNode> = nodes.iter().collect();
    ordered.sort_by(|a, b| a.node_id.cmp(&b.node_id));
    let mut out = Vec::new();
    for node in ordered {
        for (field, text) in &node.fields {
            for (index, line) in text.lines().enumerate() {
                for found in regex.find_iter(line) {
                    if out.len() >= limit {
                        return Ok(out);
                    }
                    out.push(GrepMatch {
                        node_id: node.node_id.clone(),
                        field: field.clone(),
                        line: index as u32 + 1,
                        start: found.start() as u32,
                        end: found.end() as u32,
                        snippet: snippet_around(line, found.start()),
                    });
                }
            }
        }
    }
    Ok(out)
}

/// The neighbourhood of `entity` within `hops`, ordered by edge weight
/// descending then node id, at most `limit` neighbours, with at most
/// `passage_limit` passages that state the facts of those neighbours
/// (MEDULLA-FEDERATED-QUERY-R653.11).
pub fn entity_context(
    entity: &str,
    hops: u32,
    view: &dyn CorpusView,
    limit: usize,
    passage_limit: usize,
    pattern: Option<&str>,
) -> Result<EntityContext, CorpusError> {
    entity_context_from(
        &[entity.to_string()],
        hops,
        view,
        limit,
        passage_limit,
        pattern,
    )
}

/// The union of the neighbourhoods of `seeds`, each node once at its first reach; the answer
/// names the first seed, and none when the question found no seed.
pub fn entity_context_from(
    seeds: &[String],
    hops: u32,
    view: &dyn CorpusView,
    limit: usize,
    passage_limit: usize,
    pattern: Option<&str>,
) -> Result<EntityContext, CorpusError> {
    let mut found: Vec<WeightedNeighbour> = Vec::new();
    let mut reached: BTreeSet<String> = seeds.iter().cloned().collect();
    for seed in seeds {
        for neighbour in view.neighbours(seed, hops) {
            if reached.insert(neighbour.node_id.clone()) {
                found.push(neighbour);
            }
        }
    }
    found.sort_by(|a, b| {
        b.weight
            .partial_cmp(&a.weight)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| a.node_id.cmp(&b.node_id))
    });
    found.truncate(limit);
    let passages = passages_for(&found, seeds, pattern, passage_limit, view)?;
    Ok(EntityContext {
        entity: seeds.first().cloned().unwrap_or_default(),
        hops,
        neighbours: found
            .into_iter()
            .map(|n| Neighbour {
                relationship: n.relationship,
                node_id: n.node_id,
            })
            .collect(),
        passages,
    })
}

fn text_of(properties: &serde_json::Map<String, serde_json::Value>, key: &str) -> String {
    properties
        .get(key)
        .and_then(serde_json::Value::as_str)
        .unwrap_or_default()
        .to_string()
}

/// The half-open span of an atom: the derived span of an atom of derived text, else the
/// `<start>-<end>` the provenance key ends with.
fn span_of(properties: &serde_json::Map<String, serde_json::Value>, key: &str) -> (u64, u64) {
    if let Some(span) = properties.get("derived_span") {
        let at = |field: &str| span.get(field).and_then(serde_json::Value::as_u64);
        if let (Some(start), Some(end)) = (at("start_char"), at("end_char")) {
            return (start, end);
        }
    }
    key.rsplit_once('#')
        .and_then(|(_, range)| range.split_once('-'))
        .and_then(|(start, end)| Some((start.parse().ok()?, end.parse().ok()?)))
        .unwrap_or((0, 0))
}

/// The passage of one atom that states a fact, or `None` when the caller's core does not
/// hold the atom. `derived` is read from the atom's `derived` property
/// (MEDULLA-INGEST-WORKER-R922.7); an extracted atom has none.
fn passage_of(
    atom_node: &str,
    claim_id: &str,
    confidence: f64,
    via: &[String],
    view: &dyn CorpusView,
) -> Result<Option<Passage>, CorpusError> {
    let Some(atom) = view.node_properties(atom_node) else {
        return Ok(None);
    };
    let provenance_key = text_of(&atom, "provenance_key");
    let derived = atom
        .get("derived")
        .and_then(|value| serde_json::from_value::<AtomDerived>(value.clone()).ok())
        .map(|derived| DerivedMark {
            derivation: derived.derivation,
            model_id: derived.model_id,
        });
    let key_document = provenance_key
        .split_once('#')
        .map_or(provenance_key.as_str(), |(document, _)| document)
        .to_string();
    let document_id = if derived.is_some() {
        key_document
    } else {
        view.node_properties(claim_id)
            .and_then(|claim| {
                claim
                    .get("documents")
                    .and_then(serde_json::Value::as_array)
                    .and_then(|documents| documents.first())
                    .and_then(serde_json::Value::as_str)
                    .map(str::to_string)
            })
            .unwrap_or(key_document)
    };
    let (span_start, span_end) = span_of(&atom, &provenance_key);
    let fact = text_of(&atom, "text");
    // The evidence sentence: the span of the document the fact was read from. An atom of derived
    // text is itself that text. An unreadable document refuses; the fact never stands in.
    let text = if derived.is_some() {
        fact.clone()
    } else {
        let document =
            view.document_text(&document_id)
                .map_err(|reason| CorpusError::DocumentUnreadable {
                    document_id: document_id.clone(),
                    reason,
                })?;
        document
            .chars()
            .skip(usize::try_from(span_start).unwrap_or(usize::MAX))
            .take(usize::try_from(span_end.saturating_sub(span_start)).unwrap_or(0))
            .collect::<String>()
    };
    let chunk = atom.get("chunk").filter(|chunk| chunk.is_object());
    let heading_path = chunk
        .and_then(|chunk| chunk.get("heading_path"))
        .and_then(serde_json::Value::as_array)
        .map(|path| {
            path.iter()
                .filter_map(|heading| heading.as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default();
    let chunk_kind = chunk
        .and_then(|chunk| chunk.get("kind"))
        .and_then(serde_json::Value::as_str)
        .map_or_else(|| text_of(&atom, "kind"), str::to_string);
    let atom_id = match text_of(&atom, "atom_id") {
        id if id.is_empty() => atom_node.to_string(),
        id => id,
    };
    Ok(Some(Passage {
        atom_id,
        document_id,
        provenance_key,
        span_start,
        span_end,
        text,
        fact,
        heading_path,
        chunk_kind,
        derived,
        confidence,
        via: via.to_vec(),
    }))
}

/// The passages that state the facts of the returned `neighbours`
/// (MEDULLA-FEDERATED-QUERY-R653.11): for each edge that holds a `FactProvenance` node, the
/// atoms of its claims, found through `atom_of`. They rank by the candidate-local BM25 of
/// `pattern` over the atom text when `pattern` is set, else by fact confidence; ties break by
/// atom id, and the list stops at `passage_limit`. An atom the caller's core does not hold is
/// absent.
///
/// Beside each found node's via-path edge, the facts anchored at any of `seeds` are inspected:
/// the walk starts `reached` with the seeds, so a seed never becomes a found node and a fact
/// whose endpoint is a seed (wickham → elizabeth) is no via-path edge of the reach that found
/// the node. Pairing the seed set with every found node keeps a passage per returned fact
/// (MEDULLA-FEDERATED-QUERY-R653.12). Bounded: the caller's seed list is at most
/// [`SEED_COUNT`], one lookup per seed × found node.
pub fn passages_for(
    neighbours: &[WeightedNeighbour],
    seeds: &[String],
    pattern: Option<&str>,
    passage_limit: usize,
    view: &dyn CorpusView,
) -> Result<Vec<Passage>, CorpusError> {
    if passage_limit == 0 {
        return Ok(Vec::new());
    }
    let mut seen: BTreeSet<String> = BTreeSet::new();
    let mut found: Vec<Passage> = Vec::new();
    for neighbour in neighbours {
        // The fact endpoints adjacent to this found node: its via path's parent,
        // then every seed (a repeated endpoint is deduplicated by `seen`).
        let mut endpoints: Vec<&str> = Vec::new();
        if let Some(at) = neighbour.via.len().checked_sub(2) {
            if let Some(parent) = neighbour.via.get(at) {
                endpoints.push(parent.as_str());
            }
        }
        endpoints.extend(seeds.iter().map(String::as_str));
        for endpoint in endpoints {
            for link in view.fact_links(endpoint, &neighbour.node_id) {
                for claim_id in &link.claim_ids {
                    for atom_node in view.claim_atoms(claim_id) {
                        let Some(passage) = passage_of(
                            &atom_node,
                            claim_id,
                            link.confidence,
                            &neighbour.via,
                            view,
                        )?
                        else {
                            continue;
                        };
                        if seen.insert(passage.atom_id.clone()) {
                            found.push(passage);
                        }
                    }
                }
            }
        }
    }
    match pattern.filter(|pattern| !pattern.trim().is_empty()) {
        Some(pattern) => {
            let texts: Vec<&str> = found.iter().map(|p| p.text.as_str()).collect();
            let scores = bm25::scores(&texts, pattern);
            let mut ranked: Vec<(f64, Passage)> = scores.into_iter().zip(found).collect();
            ranked.sort_by(|a, b| {
                b.0.partial_cmp(&a.0)
                    .unwrap_or(std::cmp::Ordering::Equal)
                    .then_with(|| a.1.atom_id.cmp(&b.1.atom_id))
            });
            found = ranked.into_iter().map(|(_, passage)| passage).collect();
        }
        None => found.sort_by(|a, b| {
            b.confidence
                .partial_cmp(&a.confidence)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then_with(|| a.atom_id.cmp(&b.atom_id))
        }),
    }
    found.truncate(passage_limit);
    Ok(found)
}

/// Turns of `session_id` ordered by ordinal; with `pattern`, only those whose
/// text holds it as a case-insensitive literal. Snippets are at most
/// [`SNIPPET_BYTES`].
pub fn session_hits(
    session_id: &str,
    pattern: Option<&str>,
    turns: &[TurnRecord],
    limit: usize,
) -> Vec<SessionHit> {
    let needle = pattern.map(str::to_lowercase).filter(|p| !p.is_empty());
    let mut chosen: Vec<&TurnRecord> = turns
        .iter()
        .filter(|t| t.session_id == session_id)
        .collect();
    chosen.sort_by_key(|turn| turn.ordinal);
    let mut out = Vec::new();
    for turn in chosen {
        let at = match &needle {
            None => 0,
            Some(n) => {
                let lowered = turn.text.to_lowercase();
                match lowered.find(n.as_str()) {
                    // Offsets of the lowered text only carry over when casing kept lengths.
                    Some(i) if lowered.len() == turn.text.len() => i,
                    Some(_) => 0,
                    None => continue,
                }
            }
        };
        if out.len() >= limit {
            break;
        }
        out.push(SessionHit {
            session_id: turn.session_id.clone(),
            ordinal: turn.ordinal,
            role: turn.role.clone(),
            snippet: snippet_around(&turn.text, at),
        });
    }
    out
}

/// Shortest paths from `answer_ref` to every source it reaches over
/// [`LINEAGE_RELATIONSHIPS`], breadth first, at most `depth` hops, at most
/// `limit` paths. A visited node is never repeated.
pub fn lineage_path(
    answer_ref: &str,
    depth: u32,
    limit: usize,
    view: &dyn CorpusView,
) -> Result<Vec<LineagePath>, CorpusError> {
    let mut seen: BTreeSet<String> = BTreeSet::from([answer_ref.to_string()]);
    let mut queue: VecDeque<(String, Vec<LineageHop>)> =
        VecDeque::from([(answer_ref.to_string(), Vec::new())]);
    let mut out = Vec::new();
    while let Some((node, path)) = queue.pop_front() {
        let at_limit = path.len() as u32 >= depth;
        let mut edges = view.sources(&node);
        if at_limit {
            if edges.iter().any(|e| !seen.contains(&e.node_id)) {
                return Err(CorpusError::LineageTooDeep { depth });
            }
            continue;
        }
        edges.sort_by(|a, b| {
            a.node_id
                .cmp(&b.node_id)
                .then(a.relationship.cmp(&b.relationship))
        });
        for edge in edges {
            if !seen.insert(edge.node_id.clone()) {
                continue;
            }
            let mut hops = path.clone();
            hops.push(edge.clone());
            out.push(LineagePath {
                answer_ref: answer_ref.to_string(),
                hops: hops.clone(),
            });
            if out.len() >= limit {
                return Ok(out);
            }
            queue.push_back((edge.node_id, hops));
        }
    }
    Ok(out)
}

fn mode_name(mode: CorpusMode) -> &'static str {
    match mode {
        CorpusMode::Grep => "grep",
        CorpusMode::Entity => "entity",
        CorpusMode::Session => "session",
        CorpusMode::Lineage => "lineage",
    }
}

/// Run one request: validate it, then call the one function of its mode.
/// `lineage_depth` is `knob retrieval.lineage_depth`.
pub fn dispatch(
    request: &CorpusRequest,
    view: &dyn CorpusView,
    lineage_depth: u32,
) -> Result<CorpusResult, CorpusError> {
    request.validate().map_err(CorpusError::Request)?;
    let limit = request.limit as usize;
    let mut result = CorpusResult::default();
    // `scanned` is set by every mode arm below, so it needs no placeholder.
    let scanned: usize;
    let (mut visited, mut hops) = (0usize, 0usize);
    let mut unavailable: Vec<String> = Vec::new();
    match request.mode {
        CorpusMode::Grep => {
            let pattern = request
                .pattern
                .as_deref()
                .ok_or(CorpusError::MissingArgument("pattern"))?;
            let nodes = view.text_nodes(request.label.as_deref());
            scanned = nodes.len();
            result.matches = grep_corpus(pattern, &nodes, limit)?;
        }
        CorpusMode::Entity => {
            let passage_limit = request.passage_limit as usize;
            let pattern = request.pattern.as_deref();
            let context = match (request.entity.as_deref(), pattern) {
                (Some(entity), _) => {
                    if !view.contains(entity) {
                        return Err(CorpusError::ScopeDenied(format!("entity `{entity}`")));
                    }
                    entity_context(entity, ENTITY_HOPS, view, limit, passage_limit, pattern)?
                }
                // A question with no entity seeds the walk from the hybrid ranking.
                (None, Some(question)) if !question.trim().is_empty() => {
                    let ranked = view.ranked_seeds(question, SEED_COUNT);
                    unavailable = ranked.unavailable;
                    entity_context_from(
                        &ranked.seeds,
                        ENTITY_HOPS,
                        view,
                        limit,
                        passage_limit,
                        pattern,
                    )?
                }
                (None, _) => return Err(CorpusError::MissingArgument("entity")),
            };
            scanned = context.neighbours.len();
            visited = context.neighbours.len();
            result.entity = Some(context);
        }
        CorpusMode::Session => {
            let session = request
                .session_id
                .as_deref()
                .ok_or(CorpusError::MissingArgument("session_id"))?;
            let turns = view.session_turns(session);
            if turns.is_empty() {
                return Err(CorpusError::ScopeDenied(format!("session `{session}`")));
            }
            scanned = turns.len();
            result.session = session_hits(session, request.pattern.as_deref(), &turns, limit);
        }
        CorpusMode::Lineage => {
            let answer = request
                .answer_ref
                .as_deref()
                .ok_or(CorpusError::MissingArgument("answer_ref"))?;
            result.lineage = lineage_path(answer, lineage_depth, limit, view)?;
            scanned = result.lineage.len();
            hops = result
                .lineage
                .iter()
                .map(|p| p.hops.len())
                .max()
                .unwrap_or(0);
        }
    }
    let rows = result.matches.len()
        + usize::from(result.entity.is_some())
        + result.session.len()
        + result.lineage.len();
    result.evidence = Some(CorpusEvidence {
        mode: mode_name(request.mode).to_string(),
        scanned_nodes: scanned as u32,
        matches: rows as u32,
        visited_entities: visited as u32,
        lineage_hops: hops as u32,
        visibility_filter: String::new(),
        unavailable_generators: unavailable,
    });
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec: MEDULLA-FEDERATED-QUERY-R653.1
    #[test]
    fn types_round_trip_and_reject_oversize_pattern() {
        let request: CorpusRequest =
            serde_json::from_str(r#"{"mode":"grep","pattern":"fn main","label":"File"}"#).unwrap();
        assert_eq!(request.limit, DEFAULT_LIMIT);
        assert_eq!(request.validate(), Ok(()));
        let text = serde_json::to_string(&request).unwrap();
        assert_eq!(
            text,
            r#"{"mode":"grep","pattern":"fn main","label":"File","limit":50}"#
        );
        assert_eq!(
            serde_json::from_str::<CorpusRequest>(&text).unwrap(),
            request
        );
        assert!(serde_json::from_str::<CorpusRequest>(r#"{"mode":"guess"}"#).is_err());
        assert!(serde_json::from_str::<CorpusRequest>(r#"{"mode":"grep","tenant":"t"}"#).is_err());

        let edge = CorpusRequest {
            pattern: Some("a".repeat(MAX_PATTERN_BYTES)),
            limit: MAX_LIMIT,
            ..request.clone()
        };
        assert_eq!(edge.validate(), Ok(()));
        let oversize = CorpusRequest {
            pattern: Some("a".repeat(MAX_PATTERN_BYTES + 1)),
            ..request.clone()
        };
        assert_eq!(
            oversize.validate(),
            Err(CorpusRequestError::PatternTooLong(MAX_PATTERN_BYTES + 1))
        );
        for limit in [0, MAX_LIMIT + 1] {
            let bad = CorpusRequest {
                limit,
                ..request.clone()
            };
            assert_eq!(
                bad.validate(),
                Err(CorpusRequestError::LimitOutOfRange(limit))
            );
        }

        let grep = GrepMatch {
            node_id: "n1".into(),
            field: "body".into(),
            line: 3,
            start: 4,
            end: 11,
            snippet: "fn main()".into(),
        };
        let entity = EntityContext {
            entity: "e1".into(),
            hops: 1,
            neighbours: vec![Neighbour {
                relationship: "MENTIONS".into(),
                node_id: "n2".into(),
            }],
            passages: Vec::new(),
        };
        let session = SessionHit {
            session_id: "s1".into(),
            ordinal: 2,
            role: "user".into(),
            snippet: "hello".into(),
        };
        let lineage = LineagePath {
            answer_ref: "a1".into(),
            hops: vec![LineageHop {
                node_id: "doc-1".into(),
                relationship: "CITES".into(),
            }],
        };
        let back: GrepMatch = serde_json::from_str(&serde_json::to_string(&grep).unwrap()).unwrap();
        assert_eq!(back, grep);
        let back: EntityContext =
            serde_json::from_str(&serde_json::to_string(&entity).unwrap()).unwrap();
        assert_eq!(back, entity);
        let back: SessionHit =
            serde_json::from_str(&serde_json::to_string(&session).unwrap()).unwrap();
        assert_eq!(back, session);
        let back: LineagePath =
            serde_json::from_str(&serde_json::to_string(&lineage).unwrap()).unwrap();
        assert_eq!(back, lineage);
    }
}

#[cfg(test)]
mod mode_tests {
    use super::*;

    fn node(id: &str, field: &str, text: &str) -> TextNode {
        TextNode {
            node_id: id.into(),
            fields: vec![(field.into(), text.into())],
        }
    }

    struct Fixture {
        nodes: Vec<TextNode>,
        neighbours: Vec<WeightedNeighbour>,
        turns: Vec<TurnRecord>,
        edges: Vec<(String, LineageHop)>,
    }

    impl CorpusView for Fixture {
        fn text_nodes(&self, _label: Option<&str>) -> Vec<TextNode> {
            self.nodes.clone()
        }
        fn neighbours(&self, _entity: &str, _hops: u32) -> Vec<WeightedNeighbour> {
            self.neighbours.clone()
        }
        fn session_turns(&self, _session_id: &str) -> Vec<TurnRecord> {
            self.turns.clone()
        }
        fn contains(&self, node_id: &str) -> bool {
            node_id != "hidden"
        }
        fn sources(&self, node_id: &str) -> Vec<LineageHop> {
            self.edges
                .iter()
                .filter(|(from, _)| from == node_id)
                .map(|(_, hop)| hop.clone())
                .collect()
        }
        fn fact_links(&self, _from: &str, _to: &str) -> Vec<FactLink> {
            Vec::new()
        }
        fn claim_atoms(&self, _claim_id: &str) -> Vec<String> {
            Vec::new()
        }
        fn node_properties(
            &self,
            _node_id: &str,
        ) -> Option<serde_json::Map<String, serde_json::Value>> {
            None
        }
        fn document_text(&self, _document_id: &str) -> Result<String, String> {
            Err("no document".to_string())
        }
        fn ranked_seeds(&self, _pattern: &str, _n: usize) -> RankedSeeds {
            RankedSeeds::default()
        }
    }

    fn fixture() -> Fixture {
        let neighbour = |id: &str, w: f64| WeightedNeighbour {
            node_id: id.into(),
            relationship: "MENTIONS".into(),
            weight: w,
            via: vec!["e".into(), id.into()],
        };
        let turn = |s: &str, o: u32, text: &str| TurnRecord {
            session_id: s.into(),
            ordinal: o,
            role: "user".into(),
            text: text.into(),
        };
        let hop = |from: &str, to: &str, rel: &str| {
            (
                from.to_string(),
                LineageHop {
                    node_id: to.into(),
                    relationship: rel.into(),
                },
            )
        };
        Fixture {
            nodes: vec![
                node("n2", "body", "alpha\nfoo bar foo"),
                node("n1", "body", "foo first"),
            ],
            neighbours: vec![
                neighbour("b", 0.5),
                neighbour("e", 1.0),
                neighbour("a", 0.5),
                neighbour("e0", 2.0),
            ],
            turns: vec![
                turn("s", 3, "third Needle"),
                turn("s", 1, "first"),
                turn("other", 2, "needle elsewhere"),
                turn("s", 2, "second needle here"),
            ],
            edges: vec![
                hop("ans", "src1", "DERIVED_FROM"),
                hop("ans", "src2", "CITES"),
                hop("src1", "deep", "GENERATED_BY"),
                hop("deep", "ans", "CITES"),
                hop("deep", "deeper", "CITES"),
            ],
        }
    }

    // spec: MEDULLA-FEDERATED-QUERY-R653.2
    #[test]
    fn grep_order_limit_and_snippet() {
        let view = fixture();
        let all = grep_corpus("foo", &view.nodes, 10).unwrap();
        let ids: Vec<(&str, u32, u32, u32)> = all
            .iter()
            .map(|m| (m.node_id.as_str(), m.line, m.start, m.end))
            .collect();
        assert_eq!(
            ids,
            vec![("n1", 1, 0, 3), ("n2", 2, 0, 3), ("n2", 2, 8, 11)]
        );
        assert_eq!(grep_corpus("foo", &view.nodes, 2).unwrap().len(), 2);

        let long = node(
            "big",
            "body",
            &format!("{}needle{}", "x".repeat(300), "y".repeat(300)),
        );
        let hit = &grep_corpus("needle", &[long], 5).unwrap()[0];
        assert!(hit.snippet.len() <= SNIPPET_BYTES && hit.snippet.contains("needle"));

        // Linear-time engine: look-around is refused, an oversize program is refused.
        assert!(matches!(
            grep_corpus("(?=a)a", &view.nodes, 5),
            Err(CorpusError::RegexTooComplex(_))
        ));
        assert!(matches!(
            grep_corpus("(((a{100}){100}){100})", &view.nodes, 5),
            Err(CorpusError::RegexTooComplex(_))
        ));
        let too_long = "a".repeat(MAX_PATTERN_BYTES + 1);
        assert!(matches!(
            grep_corpus(&too_long, &view.nodes, 5),
            Err(CorpusError::RegexTooComplex(_))
        ));
    }

    // spec: MEDULLA-FEDERATED-QUERY-R653.8
    #[test]
    fn entity_context_order() {
        let view = fixture();
        let ctx = entity_context("e", ENTITY_HOPS, &view, 10, 0, None).unwrap();
        let ids: Vec<&str> = ctx.neighbours.iter().map(|n| n.node_id.as_str()).collect();
        assert_eq!(
            ids,
            vec!["e0", "a", "b"],
            "weight descending, then id; entity excluded"
        );
        assert_eq!(ctx.hops, ENTITY_HOPS);
        assert_eq!(
            entity_context("e", 1, &view, 2, 0, None)
                .unwrap()
                .neighbours
                .len(),
            2
        );
    }

    // spec: MEDULLA-FEDERATED-QUERY-R653.9
    #[test]
    fn session_hits_order() {
        let view = fixture();
        let all = session_hits("s", None, &view.turns, 10);
        let ordinals: Vec<u32> = all.iter().map(|h| h.ordinal).collect();
        assert_eq!(ordinals, vec![1, 2, 3]);
        let hits = session_hits("s", Some("NEEDLE"), &view.turns, 10);
        let ordinals: Vec<u32> = hits.iter().map(|h| h.ordinal).collect();
        assert_eq!(
            ordinals,
            vec![2, 3],
            "case-insensitive literal, this session only"
        );
        let long = TurnRecord {
            session_id: "s".into(),
            ordinal: 9,
            role: "assistant".into(),
            text: "z".repeat(500),
        };
        assert!(session_hits("s", None, &[long], 1)[0].snippet.len() <= SNIPPET_BYTES);
        assert_eq!(session_hits("s", None, &view.turns, 1).len(), 1);
    }

    // spec: MEDULLA-FEDERATED-QUERY-R653.10
    #[test]
    fn lineage_depth_and_cycles() {
        let view = fixture();
        let paths = lineage_path("ans", 8, 50, &view).unwrap();
        let reached: Vec<&str> = paths
            .iter()
            .map(|p| p.hops.last().unwrap().node_id.as_str())
            .collect();
        // The cycle back to `ans` is never repeated; breadth-first, id order.
        assert_eq!(reached, vec!["src1", "src2", "deep", "deeper"]);
        assert_eq!(paths[2].hops.len(), 2, "shortest hop list");
        assert_eq!(paths[2].hops[1].relationship, "GENERATED_BY");
        // MEDULLA-FEDERATED-QUERY-R653.4: sources past the depth are refused, not cut.
        assert_eq!(
            lineage_path("ans", 1, 50, &view),
            Err(CorpusError::LineageTooDeep { depth: 1 })
        );
        assert_eq!(lineage_path("ans", 8, 3, &view).unwrap().len(), 3);
    }

    // spec: MEDULLA-FEDERATED-QUERY-R653.4
    // spec: MEDULLA-FEDERATED-QUERY-R653.5
    #[test]
    fn scope_refusals_and_evidence_counts() {
        let view = fixture();
        let ask = |mode, f: fn(&mut CorpusRequest)| {
            let mut r = CorpusRequest {
                mode,
                pattern: None,
                label: None,
                entity: None,
                session_id: None,
                answer_ref: None,
                limit: 50,
                passage_limit: DEFAULT_PASSAGE_LIMIT,
            };
            f(&mut r);
            dispatch(&r, &view, 8)
        };
        assert!(matches!(
            ask(CorpusMode::Entity, |r| r.entity = Some("hidden".into())),
            Err(CorpusError::ScopeDenied(_))
        ));
        let empty = Fixture {
            turns: Vec::new(),
            ..fixture()
        };
        let session = CorpusRequest {
            mode: CorpusMode::Session,
            pattern: None,
            label: None,
            entity: None,
            session_id: Some("s".into()),
            answer_ref: None,
            limit: 50,
            passage_limit: DEFAULT_PASSAGE_LIMIT,
        };
        assert!(matches!(
            dispatch(&session, &empty, 8),
            Err(CorpusError::ScopeDenied(_))
        ));
        let lineage = ask(CorpusMode::Lineage, |r| r.answer_ref = Some("ans".into())).unwrap();
        let evidence = lineage.evidence.unwrap();
        assert_eq!(evidence.mode, "lineage");
        assert_eq!(evidence.matches as usize, lineage.lineage.len());
        assert_eq!(evidence.lineage_hops, 3);
        let grep = ask(CorpusMode::Grep, |r| r.pattern = Some("foo".into())).unwrap();
        assert_eq!(
            grep.evidence.unwrap().scanned_nodes as usize,
            view.nodes.len()
        );
    }

    // spec: MEDULLA-FEDERATED-QUERY-R653.3
    #[test]
    fn dispatch_calls_the_one_function_of_each_mode() {
        let view = fixture();
        let request = |mode, f: fn(&mut CorpusRequest)| {
            let mut r = CorpusRequest {
                mode,
                pattern: None,
                label: None,
                entity: None,
                session_id: None,
                answer_ref: None,
                limit: 50,
                passage_limit: DEFAULT_PASSAGE_LIMIT,
            };
            f(&mut r);
            r
        };
        let grep = request(CorpusMode::Grep, |r| r.pattern = Some("foo".into()));
        assert_eq!(
            dispatch(&grep, &view, 8).unwrap().matches,
            grep_corpus("foo", &view.nodes, 50).unwrap()
        );
        let entity = request(CorpusMode::Entity, |r| r.entity = Some("e".into()));
        assert_eq!(
            dispatch(&entity, &view, 8).unwrap().entity,
            Some(
                entity_context(
                    "e",
                    ENTITY_HOPS,
                    &view,
                    50,
                    DEFAULT_PASSAGE_LIMIT as usize,
                    None
                )
                .unwrap()
            )
        );
        let session = request(CorpusMode::Session, |r| r.session_id = Some("s".into()));
        assert_eq!(
            dispatch(&session, &view, 8).unwrap().session,
            session_hits("s", None, &view.turns, 50)
        );
        let lineage = request(CorpusMode::Lineage, |r| r.answer_ref = Some("ans".into()));
        assert_eq!(
            dispatch(&lineage, &view, 8).unwrap().lineage,
            lineage_path("ans", 8, 50, &view).unwrap()
        );
        let bare = request(CorpusMode::Grep, |_| {});
        assert_eq!(
            dispatch(&bare, &view, 8),
            Err(CorpusError::MissingArgument("pattern"))
        );
        let bad = request(CorpusMode::Grep, |r| r.limit = 0);
        assert!(matches!(
            dispatch(&bad, &view, 8),
            Err(CorpusError::Request(CorpusRequestError::LimitOutOfRange(0)))
        ));
    }
}

#[cfg(test)]
mod passage_tests {
    use super::*;
    use serde_json::{json, Map, Value};
    use std::collections::BTreeMap;

    /// A walk of three nodes around the seed `darcy`, whose mention `mr-darcy` is linked by
    /// `owl:sameAs`, with the facts and atoms that state each edge.
    struct Passages {
        neighbours: Vec<WeightedNeighbour>,
        facts: Vec<(String, String, FactLink)>,
        atoms: BTreeMap<String, Vec<String>>,
        nodes: BTreeMap<String, Map<String, Value>>,
        documents: BTreeMap<String, String>,
        seeds: Vec<String>,
        vector_unavailable: bool,
    }

    impl CorpusView for Passages {
        fn text_nodes(&self, _label: Option<&str>) -> Vec<TextNode> {
            Vec::new()
        }
        fn neighbours(&self, _entity: &str, _hops: u32) -> Vec<WeightedNeighbour> {
            self.neighbours.clone()
        }
        fn session_turns(&self, _session_id: &str) -> Vec<TurnRecord> {
            Vec::new()
        }
        fn contains(&self, _node_id: &str) -> bool {
            true
        }
        fn sources(&self, _node_id: &str) -> Vec<LineageHop> {
            Vec::new()
        }
        fn fact_links(&self, from: &str, to: &str) -> Vec<FactLink> {
            self.facts
                .iter()
                .filter(|(a, b, _)| (a == from && b == to) || (a == to && b == from))
                .map(|(_, _, link)| link.clone())
                .collect()
        }
        fn claim_atoms(&self, claim_id: &str) -> Vec<String> {
            self.atoms.get(claim_id).cloned().unwrap_or_default()
        }
        fn node_properties(&self, node_id: &str) -> Option<Map<String, Value>> {
            self.nodes.get(node_id).cloned()
        }
        fn document_text(&self, document_id: &str) -> Result<String, String> {
            self.documents
                .get(document_id)
                .cloned()
                .ok_or_else(|| "blob unreadable".to_string())
        }
        fn ranked_seeds(&self, _pattern: &str, n: usize) -> RankedSeeds {
            RankedSeeds {
                seeds: self.seeds.iter().take(n).cloned().collect(),
                unavailable: if self.vector_unavailable {
                    vec!["vector".to_string()]
                } else {
                    Vec::new()
                },
            }
        }
    }

    fn object(value: Value) -> Map<String, Value> {
        value.as_object().cloned().unwrap_or_default()
    }

    fn walk(id: &str, relationship: &str, via: &[&str]) -> WeightedNeighbour {
        WeightedNeighbour {
            node_id: id.into(),
            relationship: relationship.into(),
            weight: 1.0,
            via: via.iter().map(|node| (*node).to_string()).collect(),
        }
    }

    fn link(claim: &str, confidence: f64) -> FactLink {
        FactLink {
            claim_ids: vec![claim.into()],
            confidence,
        }
    }

    fn fixture() -> Passages {
        let atom = |id: &str, text: &str, key: &str| {
            object(json!({
                "type": "KnowledgeAtom", "atom_id": id, "kind": "fact",
                "text": text, "provenance_key": key,
            }))
        };
        let mut nodes = BTreeMap::new();
        nodes.insert(
            "knowledge_atom:a1".to_string(),
            atom("a1", "darcy hasFriend bingley", "doc-1#10-38"),
        );
        nodes.insert(
            "knowledge_atom:a2".to_string(),
            atom("a2", "mr-darcy marriedTo elizabeth", "doc-2#5-38"),
        );
        nodes.insert(
            "knowledge_atom:a3".to_string(),
            atom("a3", "wickham knows darcy", "doc-1#60-90"),
        );
        nodes.insert(
            "candidate_claim:c2".to_string(),
            object(json!({ "documents": ["doc-2"] })),
        );
        Passages {
            neighbours: vec![
                walk("mr-darcy", SAME_AS, &["darcy", "mr-darcy"]),
                walk("bingley", "hasFriend", &["darcy", "bingley"]),
                walk(
                    "elizabeth",
                    "marriedTo",
                    &["darcy", "mr-darcy", "elizabeth"],
                ),
                walk("wickham", "knows", &["darcy", "wickham"]),
            ],
            facts: vec![
                (
                    "darcy".into(),
                    "bingley".into(),
                    link("candidate_claim:c1", 0.9),
                ),
                (
                    "mr-darcy".into(),
                    "elizabeth".into(),
                    link("candidate_claim:c2", 0.6),
                ),
                (
                    "wickham".into(),
                    "darcy".into(),
                    link("candidate_claim:c3", 0.6),
                ),
            ],
            atoms: BTreeMap::from([
                (
                    "candidate_claim:c1".to_string(),
                    vec!["knowledge_atom:a1".to_string()],
                ),
                (
                    "candidate_claim:c2".to_string(),
                    vec!["knowledge_atom:a2".to_string()],
                ),
                (
                    "candidate_claim:c3".to_string(),
                    vec!["knowledge_atom:a3".to_string()],
                ),
            ]),
            nodes,
            documents: BTreeMap::from([
                (
                    "doc-1".to_string(),
                    format!(
                        "{}Darcy is a friend of Bingley{}Wickham knows Darcy and Wickham",
                        " ".repeat(10),
                        " ".repeat(22)
                    ),
                ),
                (
                    "doc-2".to_string(),
                    format!("{}Mr Darcy married Elizabeth Bennet", " ".repeat(5)),
                ),
            ]),
            seeds: vec!["darcy".to_string()],
            vector_unavailable: true,
        }
    }

    fn ids(passages: &[Passage]) -> Vec<&str> {
        passages.iter().map(|p| p.atom_id.as_str()).collect()
    }

    // spec: MEDULLA-FEDERATED-QUERY-R653.11
    #[test]
    fn entity_passages_follow_same_as_and_rank_by_pattern() {
        let view = fixture();
        let request = |pattern: Option<&str>, passage_limit: u32| CorpusRequest {
            mode: CorpusMode::Entity,
            pattern: pattern.map(str::to_string),
            label: None,
            entity: Some("darcy".into()),
            session_id: None,
            answer_ref: None,
            limit: 50,
            passage_limit,
        };

        // Without a pattern the passages rank by fact confidence, ties by atom id; the fact of
        // a linked mention joins, and its `via` carries the `owl:sameAs` hop.
        let plain = dispatch(&request(None, 10), &view, 8).unwrap();
        let passages = plain.entity.unwrap().passages;
        assert_eq!(ids(&passages), vec!["a1", "a2", "a3"]);
        let linked = &passages[1];
        assert_eq!(linked.via, vec!["darcy", "mr-darcy", "elizabeth"]);
        assert_eq!(linked.document_id, "doc-2", "the claim's document wins");
        assert_eq!((linked.span_start, linked.span_end), (5, 38));
        assert_eq!(
            linked.text, "Mr Darcy married Elizabeth Bennet",
            "the source sentence"
        );
        assert_eq!(
            linked.fact, "mr-darcy marriedTo elizabeth",
            "the fact is apart"
        );
        assert_eq!(linked.derived, None);
        assert_eq!(
            passages[0].document_id, "doc-1",
            "no claim node: the key's document"
        );

        // With a pattern they rank by the candidate-local BM25 of the atom text.
        let ranked = dispatch(&request(Some("Darcy and Wickham"), 10), &view, 8).unwrap();
        let ranked = ranked.entity.unwrap().passages;
        assert_eq!(
            ranked[0].atom_id, "a3",
            "the passage that holds both names first"
        );
        assert_eq!(ids(&ranked).len(), 3);

        // A question that names no entity seeds the walk from the one hybrid ranking.
        let question = CorpusRequest {
            entity: None,
            ..request(Some("Darcy and Wickham"), 10)
        };
        let answered = dispatch(&question, &view, 8).unwrap();
        assert_eq!(
            answered.evidence.unwrap().unavailable_generators,
            vec!["vector".to_string()],
            "an empty semantic index is reported, the answer still ranks"
        );
        let seeded = answered.entity.unwrap();
        assert_eq!(seeded.entity, "darcy");
        assert_eq!(ids(&seeded.passages)[0], "a3");
        let unseeded = Passages {
            seeds: Vec::new(),
            ..fixture()
        };
        let empty = dispatch(&question, &unseeded, 8).unwrap().entity.unwrap();
        assert!(empty.entity.is_empty() && empty.passages.is_empty());
        let bare = CorpusRequest {
            entity: None,
            ..request(None, 10)
        };
        assert_eq!(
            dispatch(&bare, &view, 8),
            Err(CorpusError::MissingArgument("entity"))
        );

        // The list stops at `passage_limit`; 0 returns no passage.
        let one = dispatch(&request(Some("Darcy and Wickham"), 1), &view, 8).unwrap();
        assert_eq!(ids(&one.entity.unwrap().passages), vec!["a3"]);
        let none = dispatch(&request(None, 0), &view, 8).unwrap();
        assert!(none.entity.unwrap().passages.is_empty());

        // A passage the caller may not read is absent.
        let mut hidden = fixture();
        hidden.nodes.remove("knowledge_atom:a1");
        let answer = dispatch(&request(None, 10), &hidden, 8).unwrap();
        assert_eq!(ids(&answer.entity.unwrap().passages), vec!["a2", "a3"]);

        // A document whose text cannot be read refuses; the fact never stands in for the span.
        let mut unreadable = fixture();
        unreadable.documents.remove("doc-2");
        assert_eq!(
            dispatch(&request(None, 10), &unreadable, 8),
            Err(CorpusError::DocumentUnreadable {
                document_id: "doc-2".into(),
                reason: "blob unreadable".into(),
            })
        );

        // The bound is checked before any mode runs.
        assert_eq!(
            request(None, MAX_PASSAGE_LIMIT + 1).validate(),
            Err(CorpusRequestError::PassageLimitOutOfRange(
                MAX_PASSAGE_LIMIT + 1
            ))
        );
        assert_eq!(request(None, MAX_PASSAGE_LIMIT).validate(), Ok(()));
    }

    // spec: MEDULLA-FEDERATED-QUERY-R653.12
    #[test]
    fn a_seed_anchored_fact_keeps_its_passage_when_another_seed_reaches_the_node() {
        // The served scenario of R653.12: "Darcy and Wickham" seeds the walk with
        // both names, elizabeth is reached through darcy's sameAs closure, and the
        // fact wickham -> elizabeth is anchored at the seed wickham — which the
        // walk never turns into a found node (the seeds start `reached`). Only
        // inspecting each found node's via-path edge lost that fact's passage:
        // the seed set is inspected beside the via path.
        let mut view = fixture();
        view.seeds = vec!["darcy".to_string(), "wickham".to_string()];
        view.facts.push((
            "wickham".into(),
            "elizabeth".into(),
            link("candidate_claim:c4", 0.7),
        ));
        view.atoms.insert(
            "candidate_claim:c4".to_string(),
            vec!["knowledge_atom:a4".to_string()],
        );
        view.nodes.insert(
            "knowledge_atom:a4".to_string(),
            object(json!({
                "type": "KnowledgeAtom", "atom_id": "a4", "kind": "fact",
                "text": "wickham leftTown elizabeth", "provenance_key": "doc-2#5-38",
            })),
        );
        let question = CorpusRequest {
            mode: CorpusMode::Entity,
            pattern: Some("Darcy and Wickham".into()),
            label: None,
            entity: None,
            session_id: None,
            answer_ref: None,
            limit: 50,
            passage_limit: 10,
        };
        let answered = dispatch(&question, &view, 8).unwrap().entity.unwrap();
        let ids = ids(&answered.passages);
        assert!(
            ids.contains(&"a4"),
            "the seed-anchored fact keeps its passage: {ids:?}"
        );
        assert!(
            ids.contains(&"a1") && ids.contains(&"a2"),
            "the via-path passages are kept: {ids:?}"
        );
    }

    // spec: MEDULLA-INGEST-WORKER-R922.7
    #[test]
    fn passage_of_a_derived_atom_names_its_model() {
        let mut view = fixture();
        view.nodes.insert(
            "knowledge_atom:a1".to_string(),
            object(json!({
                "type": "KnowledgeAtom", "atom_id": "a1", "kind": "fact",
                "text": "Darcy is a friend of Bingley",
                "provenance_key": "doc-1#unit:p3",
                "derived": { "derivation": "ocr", "model_id": "recorded-ocr" },
                "derived_span": { "start_char": 0, "end_char": 28 },
            })),
        );
        let request = CorpusRequest {
            mode: CorpusMode::Entity,
            pattern: None,
            label: None,
            entity: Some("darcy".into()),
            session_id: None,
            answer_ref: None,
            limit: 50,
            passage_limit: 10,
        };
        let passages = dispatch(&request, &view, 8)
            .unwrap()
            .entity
            .unwrap()
            .passages;
        let derived = passages.iter().find(|p| p.atom_id == "a1").unwrap();
        assert_eq!(
            derived.derived,
            Some(DerivedMark {
                derivation: "ocr".into(),
                model_id: "recorded-ocr".into(),
            })
        );
        assert_eq!(derived.document_id, "doc-1");
        assert_eq!((derived.span_start, derived.span_end), (0, 28));
        let extracted = passages.iter().find(|p| p.atom_id == "a2").unwrap();
        assert_eq!(extracted.derived, None, "an extracted atom is not marked");
    }
}
