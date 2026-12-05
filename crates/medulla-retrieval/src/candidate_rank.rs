//! The one candidate gather and blended ranking of hybrid retrieval
//! (MEDULLA-FEDERATED-QUERY-R090.2, R751.1, R653.11).
//!
//! `Discover` in the gateway and the seeding of entity passages in corpus retrieval both rank
//! through [`gather_candidates`] and [`blend_score`], so there is one ranking. Dense candidates
//! come from the semantic index and are over-fetched for the keyword re-rank; with no
//! embedding the bounded keyword scan runs alone. Nothing here writes.

use std::collections::BTreeSet;

use medulla_graph_core::graph::GraphCore;
use medulla_types::msgpack::RDF_MULTI_VALUE_KEY;

/// Over-fetch factor of the dense arm.
pub const FANOUT: usize = 4;
/// Most nodes the keyword-only scan reads.
pub const LEX_SCAN_CAP: usize = 4096;
/// Weight of the dense signal when both signals are present.
pub const SEM_WEIGHT: f32 = 0.6;
/// Weight of the keyword signal when both signals are present.
pub const KW_WEIGHT: f32 = 0.4;

/// The RDF predicate whose literals stand in for an absent `name` property.
const RDFS_LABEL: &str = "http://www.w3.org/2000/01/rdf-schema#label";
/// The RDF predicate whose literals stand in for an absent `description` property.
const DCTERMS_DESCRIPTION: &str = "http://purl.org/dc/terms/description";

fn decode(blob: &[u8]) -> serde_json::Map<String, serde_json::Value> {
    medulla_types::msgpack::decode_property_object(blob).unwrap_or_default()
}

/// Read a node's human-readable `(name, description, type)` triple from its property blob.
/// `name` falls back to the node id, `type` to a `node_type` field, and a missing or
/// undecodable blob yields `(id, "", "")`.
pub fn node_text(core: &GraphCore, node_id: &str) -> (String, String, String) {
    let Some(blob) = core.get_node_properties(node_id) else {
        return (node_id.to_string(), String::new(), String::new());
    };
    let obj = decode(&blob);
    let get = |k: &str| {
        obj.get(k)
            .and_then(serde_json::Value::as_str)
            .unwrap_or("")
            .to_string()
    };
    let name = {
        let n = get("name");
        if n.is_empty() {
            node_id.to_string()
        } else {
            n
        }
    };
    let ntype = {
        let t = get("type");
        if t.is_empty() {
            get("node_type")
        } else {
            t
        }
    };
    (name, get("description"), ntype)
}

/// The lexical value of one stored property cell: a typed RDF cell `{value, ..}` or a bare string.
fn cell_text(cell: &serde_json::Value) -> Option<&str> {
    match cell {
        serde_json::Value::Object(m) => m.get("value").and_then(serde_json::Value::as_str),
        serde_json::Value::String(s) => Some(s),
        _ => None,
    }
}

/// Every literal value of `predicate` on the node, whatever its language tag, joined by a
/// space: the first value at the predicate key and the extras under [`RDF_MULTI_VALUE_KEY`], the
/// key the RDF mapping stores colliding values under (MEDULLA-FEDERATED-QUERY-R751.1).
fn literal_text(core: &GraphCore, node_id: &str, predicate: &str) -> String {
    let Some(blob) = core.get_node_properties(node_id) else {
        return String::new();
    };
    let obj = decode(&blob);
    let mut values: Vec<&str> = Vec::new();
    if let Some(first) = obj.get(predicate).and_then(cell_text) {
        values.push(first);
    }
    if let Some(extras) = obj
        .get(RDF_MULTI_VALUE_KEY)
        .and_then(|m| m.get(predicate))
        .and_then(serde_json::Value::as_array)
    {
        values.extend(extras.iter().filter_map(cell_text));
    }
    values.join(" ")
}

/// Whether the node carries a non-empty string property `key`.
fn has_property(core: &GraphCore, node_id: &str, key: &str) -> bool {
    core.get_node_properties(node_id).is_some_and(|blob| {
        decode(&blob)
            .get(key)
            .and_then(serde_json::Value::as_str)
            .is_some_and(|v| !v.is_empty())
    })
}

/// The lexical name of a node: its `name`, else its `rdfs:label` literals.
fn lexical_name(core: &GraphCore, node_id: &str, name: &str) -> String {
    if has_property(core, node_id, "name") {
        return name.to_string();
    }
    let labels = literal_text(core, node_id, RDFS_LABEL);
    if labels.is_empty() {
        name.to_string()
    } else {
        labels
    }
}

/// The lexical description of a node: its `description`, else its `dcterms:description` literals.
fn lexical_description(core: &GraphCore, node_id: &str, description: &str) -> String {
    if !description.is_empty() {
        return description.to_string();
    }
    literal_text(core, node_id, DCTERMS_DESCRIPTION)
}

/// Fraction of the distinct query keywords that appear (as a substring, case-insensitively)
/// anywhere in a candidate's `name`/`description`/`type`: a `[0.0, 1.0]` lexical score.
pub fn keyword_overlap(kws: &[String], name: &str, description: &str, ntype: &str) -> f32 {
    if kws.is_empty() {
        return 0.0;
    }
    let haystack = format!(
        "{} {} {}",
        name.to_lowercase(),
        description.to_lowercase(),
        ntype.to_lowercase()
    );
    let matched = kws.iter().filter(|kw| haystack.contains(*kw)).count();
    matched as f32 / kws.len() as f32
}

/// The distinct non-empty lower-cased keywords, in first-seen order.
pub fn normalized_keywords(keywords: &[String]) -> Vec<String> {
    let mut seen = BTreeSet::new();
    keywords
        .iter()
        .map(|word| word.to_lowercase())
        .filter(|word| !word.is_empty() && seen.insert(word.clone()))
        .collect()
}

/// One candidate with its two raw signals.
pub struct Candidate {
    /// The node id.
    pub id: String,
    /// The dense similarity, 0 on the keyword-only path.
    pub sim: f32,
    /// The keyword overlap in `[0, 1]`.
    pub kw: f32,
}

/// The candidates of one gather.
pub struct Candidates {
    /// Every node the dense or keyword path reached.
    pub list: Vec<Candidate>,
    /// The keyword-only scan stopped at [`LEX_SCAN_CAP`].
    pub scan_capped: bool,
}

/// Dense candidates (over-fetched for the keyword re-rank) or, with no embedding, the
/// bounded keyword-only scan.
pub fn gather_candidates(
    core: &GraphCore,
    kws: &[String],
    query_embedding: &[f32],
    k: usize,
    allowed: Option<&BTreeSet<String>>,
) -> Candidates {
    let has_kw = !kws.is_empty();
    let lexical = |id: &str| {
        let (name, desc, ntype) = node_text(core, id);
        let (name, desc) = (
            lexical_name(core, id, &name),
            lexical_description(core, id, &desc),
        );
        keyword_overlap(kws, &name, &desc, &ntype)
    };
    let mut list = Vec::new();
    let mut scan_capped = false;
    if !query_embedding.is_empty() {
        let fanout = k.max(1).saturating_mul(FANOUT).max(k);
        let raw = match allowed {
            Some(allowed) => {
                core.semantic_store
                    .read()
                    .semantic_search_filtered(query_embedding, fanout, |id| allowed.contains(id))
            }
            None => core
                .semantic_store
                .read()
                .semantic_search(query_embedding, fanout),
        };
        for (id, sim) in raw {
            let kw = if has_kw { lexical(&id) } else { 0.0 };
            list.push(Candidate { id, sim, kw });
        }
    } else if has_kw {
        let mut ids = core.node_ids();
        if let Some(allowed) = allowed {
            ids.retain(|id| allowed.contains(id));
        }
        scan_capped = ids.len() > LEX_SCAN_CAP;
        for id in ids.into_iter().take(LEX_SCAN_CAP) {
            let kw = lexical(&id);
            if kw > 0.0 {
                list.push(Candidate { id, sim: 0.0, kw });
            }
        }
    }
    Candidates { list, scan_capped }
}

/// The standard-mode score: the weighted blend of both signals, or the one that is present.
pub fn blend_score(candidate: &Candidate, has_embedding: bool, has_keywords: bool) -> f32 {
    if has_embedding && has_keywords {
        SEM_WEIGHT * candidate.sim.clamp(0.0, 1.0) + KW_WEIGHT * candidate.kw
    } else if has_embedding {
        candidate.sim.clamp(0.0, 1.0)
    } else {
        candidate.kw
    }
}

/// The top `k` nodes of the standard blended ranking over `keywords` (and `query_embedding`
/// when it is not empty), ordered by score descending then id.
pub fn rank_blended(
    core: &GraphCore,
    keywords: &[String],
    query_embedding: &[f32],
    k: usize,
    allowed: Option<&BTreeSet<String>>,
) -> Vec<(String, f32)> {
    let kws = normalized_keywords(keywords);
    let (has_emb, has_kw) = (!query_embedding.is_empty(), !kws.is_empty());
    let gathered = gather_candidates(core, &kws, query_embedding, k, allowed);
    let mut ranked: Vec<(String, f32)> = gathered
        .list
        .iter()
        .map(|c| (c.id.clone(), blend_score(c, has_emb, has_kw)))
        .collect();
    ranked.sort_by(|a, b| {
        b.1.partial_cmp(&a.1)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| a.0.cmp(&b.0))
    });
    ranked.truncate(k);
    ranked
}

#[cfg(test)]
mod tests {
    use super::*;

    fn core_with(nodes: &[(&str, serde_json::Value)]) -> GraphCore {
        let core = GraphCore::new();
        for (id, props) in nodes {
            let blob = rmp_serde::to_vec_named(props).unwrap();
            core.add_node((*id).to_string(), blob);
        }
        core
    }

    // spec: MEDULLA-FEDERATED-QUERY-R653.11
    #[test]
    fn keyword_ranking_blends_and_orders_by_score_then_id() {
        let core = core_with(&[
            ("b", serde_json::json!({"name": "Darcy Wickham"})),
            ("a", serde_json::json!({"name": "Darcy"})),
            ("c", serde_json::json!({"name": "Bingley"})),
        ]);
        let kws = vec![
            "Darcy".to_string(),
            "wickham".to_string(),
            "darcy".to_string(),
        ];
        assert_eq!(normalized_keywords(&kws), vec!["darcy", "wickham"]);
        let ranked = rank_blended(&core, &kws, &[], 10, None);
        let ids: Vec<&str> = ranked.iter().map(|(id, _)| id.as_str()).collect();
        assert_eq!(
            ids,
            vec!["b", "a"],
            "full match first; no match is no candidate"
        );
        assert_eq!(ranked[0].1, 1.0);
        assert_eq!(ranked[1].1, 0.5);
        let allowed: BTreeSet<String> = ["a".to_string()].into();
        assert_eq!(rank_blended(&core, &kws, &[], 10, Some(&allowed)).len(), 1);
        let one = Candidate {
            id: "x".into(),
            sim: 0.5,
            kw: 1.0,
        };
        assert_eq!(blend_score(&one, true, true), 0.6 * 0.5 + 0.4);
        assert_eq!(blend_score(&one, true, false), 0.5);
        assert_eq!(blend_score(&one, false, true), 1.0);
    }

    fn cell(value: &str) -> serde_json::Value {
        serde_json::json!({"value": value, "datatype": "http://www.w3.org/2001/XMLSchema#string"})
    }

    fn score(core: &GraphCore, id: &str, word: &str) -> f32 {
        let allowed: BTreeSet<String> = [id.to_string()].into();
        rank_blended(core, &[word.to_string()], &[], 10, Some(&allowed))
            .first()
            .map_or(0.0, |(_, score)| *score)
    }

    // spec: MEDULLA-FEDERATED-QUERY-R751.1
    #[test]
    fn label_and_description_literals_feed_the_lexical_score() {
        let core = core_with(&[
            (
                "<urn:n1>",
                serde_json::json!({ RDFS_LABEL: cell("Orbital Relay") }),
            ),
            (
                "<urn:n2>",
                serde_json::json!({ DCTERMS_DESCRIPTION: {"value": "warehouse routing", "datatype": "x", "lang": "en"} }),
            ),
            (
                "<urn:n3>",
                serde_json::json!({ "name": "plain", RDFS_LABEL: cell("orbital") }),
            ),
        ]);
        assert_eq!(score(&core, "<urn:n1>", "orbital"), 1.0);
        assert_eq!(score(&core, "<urn:n2>", "routing"), 1.0);
        assert_eq!(
            score(&core, "<urn:n3>", "orbital"),
            0.0,
            "a name ignores the label"
        );
    }
}
