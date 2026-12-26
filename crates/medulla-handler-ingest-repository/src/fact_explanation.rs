//! The served explanation of one fact (MEDULLA-INGEST-WORKER-R921.7).
//!
//! An asserted fact reads its `FactProvenance` node, then each claim, its atom, its document and
//! the span. An entailed fact runs the one rule reasoner with `explain` over the focus triples of
//! its subject and object and keeps the proof; each asserted leaf of the proof gets its sources the
//! same way. A same-as link reads the evidence of the edge entity resolution wrote. Reads obey the
//! row-visibility check, so a hidden source is absent and never named.

use std::collections::BTreeMap;

use medulla_graph_core::graph::GraphCore;
use medulla_ingestion_types::extracted_fact::TripleWire;
use medulla_method_contract::contract::{EngineErrorCode, ServerErrorCode};
use medulla_query_types::fact_explanation::{
    ExplainFactRequest, FactExplanation, FactSource, FactStatus, LinkEvidence, MAX_EXCERPT_BYTES,
};
use medulla_query_types::rdf_report::RuleProofNode;
use medulla_rdf::oxrdf::{Literal, NamedNode, Term, Triple};
use medulla_reasoner::owl::parse_ontology;
use medulla_reasoner_datalog::rules::{facts_from_triples, reason_facts, RuleSet};

use medulla_handler_ingest_source::source_ingestion::facts::{fact_provenance_id, triple_of};

const RDF_TYPE: &str = "http://www.w3.org/1999/02/22-rdf-syntax-ns#type";
const OWL_SAME_AS: &str = "http://www.w3.org/2002/07/owl#sameAs";

/// An explanation refusal: the wire code and its detail.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExplainRefusal {
    /// The wire code.
    pub code: String,
    /// The detail.
    pub detail: String,
}

impl ExplainRefusal {
    /// The wire error text `CODE: detail`.
    pub fn message(&self) -> String {
        format!("{}: {}", self.code, self.detail)
    }
}

fn node_value(core: &GraphCore, id: &str) -> Option<serde_json::Value> {
    medulla_types::msgpack::decode_property_value(&core.get_node_properties(id)?).ok()
}

fn clip(text: &str) -> String {
    let mut end = text.len().min(MAX_EXCERPT_BYTES);
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    text[..end].to_string()
}

/// The sources behind one provenance node: each claim, its span, its document and the text.
fn sources_of(
    core: &GraphCore,
    provenance: &serde_json::Value,
    visible: &dyn Fn(&str) -> bool,
) -> Vec<FactSource> {
    let text = |key: &str| provenance.get(key).and_then(serde_json::Value::as_str);
    let model_id = text("model_id").unwrap_or_default().to_string();
    let slice_digest = text("slice_digest").unwrap_or_default().to_string();
    let mut sources = Vec::new();
    let claim_ids: Vec<String> = provenance
        .get("claim_ids")
        .and_then(serde_json::Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|id| id.as_str().map(str::to_string))
        .collect();
    for claim_id in claim_ids {
        if !visible(&claim_id) {
            continue;
        }
        let Some(claim) = node_value(core, &claim_id) else {
            continue;
        };
        let Some(evidence) = claim.pointer("/fact/evidence") else {
            continue;
        };
        let source_ref = evidence
            .get("source_ref")
            .and_then(serde_json::Value::as_str)
            .unwrap_or_default();
        let start = evidence
            .get("start")
            .and_then(serde_json::Value::as_u64)
            .unwrap_or(0);
        let end = evidence
            .get("end")
            .and_then(serde_json::Value::as_u64)
            .unwrap_or(0);
        let chunks: Vec<String> = claim
            .get("chunks")
            .and_then(serde_json::Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(|id| id.as_str().map(str::to_string))
            .collect();
        let document_id = claim
            .get("documents")
            .and_then(serde_json::Value::as_array)
            .and_then(|documents| documents.first())
            .and_then(serde_json::Value::as_str)
            .unwrap_or(source_ref)
            .to_string();
        if !visible(&document_id) {
            continue;
        }
        let excerpt = std::iter::once(source_ref.to_string())
            .chain(chunks)
            .filter(|id| visible(id))
            .filter_map(|id| node_value(core, &id))
            .find_map(|node| {
                let body = node.get("text")?.as_str()?;
                body.get(usize::try_from(start).ok()?..usize::try_from(end).ok()?)
                    .map(clip)
            })
            .unwrap_or_default();
        let derived = core
            .get_predecessors(&claim_id)
            .unwrap_or_default()
            .into_iter()
            .filter_map(|atom| node_value(core, &atom))
            .any(|atom| atom.get("derived").and_then(serde_json::Value::as_bool) == Some(true));
        sources.push(FactSource {
            claim_id,
            provenance_key: format!("{source_ref}#{start}-{end}"),
            document_id,
            span: format!("{start}..{end}"),
            excerpt,
            model_id: model_id.clone(),
            slice_digest: slice_digest.clone(),
            derived,
        });
    }
    sources
}

fn prune(node: RuleProofNode, depth: u32, max_depth: u32) -> RuleProofNode {
    if depth >= max_depth {
        return RuleProofNode {
            premises: Vec::new(),
            truncated: !node.premises.is_empty() || node.truncated,
            ..node
        };
    }
    RuleProofNode {
        premises: node
            .premises
            .into_iter()
            .map(|premise| prune(premise, depth + 1, max_depth))
            .collect(),
        ..node
    }
}

fn leaves<'a>(node: &'a RuleProofNode, out: &mut Vec<&'a RuleProofNode>) {
    if node.rule == "asserted" || node.premises.is_empty() {
        out.push(node);
    }
    node.premises
        .iter()
        .for_each(|premise| leaves(premise, out));
}

fn key_term(key: &str) -> Option<Term> {
    match key
        .strip_prefix('<')
        .and_then(|rest| rest.strip_suffix('>'))
    {
        Some(iri) => NamedNode::new(iri).ok().map(Term::from),
        None => Some(Literal::new_simple_literal(key).into()),
    }
}

/// The triple a fact of the rule reasoner stands for.
fn triple_of_fact(predicate: &str, args: &[String]) -> Option<Triple> {
    let iri = |key: &str| {
        key.strip_prefix('<')
            .and_then(|rest| rest.strip_suffix('>'))
            .and_then(|iri| NamedNode::new(iri).ok())
    };
    match args {
        [subject] => Some(Triple::new(
            iri(subject)?,
            NamedNode::new_unchecked(RDF_TYPE),
            iri(predicate)?,
        )),
        [subject, object] => Some(Triple::new(
            iri(subject)?,
            iri(predicate)?,
            key_term(object)?,
        )),
        _ => None,
    }
}

fn link_evidence(core: &GraphCore, subject: &str, object: &str) -> Option<LinkEvidence> {
    let text = |value: &serde_json::Value, key: &str| {
        value
            .get(key)
            .and_then(serde_json::Value::as_str)
            .unwrap_or_default()
            .to_string()
    };
    let list = |value: &serde_json::Value, key: &str| -> Vec<String> {
        value
            .get(key)
            .and_then(serde_json::Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(|item| item.as_str().map(str::to_string))
            .collect()
    };
    core.get_edge_properties(subject, object)
        .into_iter()
        .filter_map(|blob| medulla_types::msgpack::decode_property_value(&blob).ok())
        .find(|edge| {
            edge.get("relationship").and_then(serde_json::Value::as_str) == Some(OWL_SAME_AS)
        })
        .map(|edge| LinkEvidence {
            approval: text(&edge, "approval"),
            probability: edge
                .get("probability")
                .and_then(serde_json::Value::as_f64)
                .unwrap_or(0.0),
            features: list(&edge, "features"),
            generators: list(&edge, "generators"),
            decision_ref: text(&edge, "decision_ref"),
        })
}

/// Explain the fact `request` names (MEDULLA-INGEST-WORKER-R921.7). `graph` names the graph the
/// provenance identities were derived for, `tbox` is the ontology the facts were admitted against
/// and `visible` is the row-visibility check of the caller.
pub fn explain_fact(
    request: &ExplainFactRequest,
    graph: &str,
    core: &GraphCore,
    tbox: &[Triple],
    visible: &dyn Fn(&str) -> bool,
) -> Result<FactExplanation, ExplainRefusal> {
    let invalid = |detail: String| ExplainRefusal {
        code: EngineErrorCode::InvalidArgument.as_str().to_string(),
        detail,
    };
    let not_found = || ExplainRefusal {
        code: ServerErrorCode::FactNotFound.as_str().to_string(),
        detail: format!(
            "the graph neither asserts nor entails <{}> <{}> {}",
            request.subject, request.predicate, request.object
        ),
    };
    request.validate().map_err(invalid)?;
    let subject = NamedNode::new(&request.subject).map_err(|error| invalid(error.to_string()))?;
    let predicate =
        NamedNode::new(&request.predicate).map_err(|error| invalid(error.to_string()))?;
    // An object that is an IRI names a resource; any other text is a literal.
    let object: Term = match NamedNode::new(&request.object) {
        Ok(iri) if request.object.contains(':') => iri.into(),
        _ => Literal::new_simple_literal(request.object.as_str()).into(),
    };
    let triple = Triple::new(subject.clone(), predicate.clone(), object.clone());
    let subject_id = format!("<{}>", subject.as_str());

    // A same-as link: the evidence entity resolution wrote on the edge.
    if predicate.as_str() == OWL_SAME_AS {
        let Term::NamedNode(target) = &object else {
            return Err(not_found());
        };
        let link = link_evidence(core, &subject_id, &format!("<{}>", target.as_str()))
            .ok_or_else(not_found)?;
        return Ok(FactExplanation {
            status: FactStatus::SameAsLink,
            confidence: link.probability,
            sources: Vec::new(),
            proof: None,
            link: Some(link),
        });
    }

    // An asserted fact: its provenance node.
    let provenance_of = |fact: &Triple| -> Option<serde_json::Value> {
        let id = fact_provenance_id(graph, fact).ok()?;
        visible(&id).then(|| node_value(core, &id)).flatten()
    };
    if let Some(node) = provenance_of(&triple) {
        return Ok(FactExplanation {
            status: FactStatus::Asserted,
            confidence: node
                .get("confidence")
                .and_then(serde_json::Value::as_f64)
                .unwrap_or(1.0),
            sources: sources_of(core, &node, visible),
            proof: None,
            link: None,
        });
    }

    // An entailed fact: the rule reasoner over the focus triples, with each asserted fact's own
    // confidence, and the strongest proof of the fact.
    let mut focus = vec![subject_id.clone()];
    if let Term::NamedNode(target) = &object {
        focus.push(format!("<{}>", target.as_str()));
    }
    let focus = medulla_rdf::mapping::Focus::of_nodes(&focus);
    let abox = medulla_rdf::mapping::export_focus_triples(core, &focus).map_err(invalid)?;
    let mut all: Vec<Triple> = tbox.to_vec();
    all.extend(abox.iter().cloned());
    let ontology = parse_ontology(&all);
    let mut confidence_of: BTreeMap<(String, Vec<String>), f64> = BTreeMap::new();
    for fact in &abox {
        let Some(node) = provenance_of(fact) else {
            continue;
        };
        if let Some(confidence) = node.get("confidence").and_then(serde_json::Value::as_f64) {
            for (predicate_key, args, _) in facts_from_triples(std::slice::from_ref(fact)) {
                confidence_of.insert((predicate_key, args), confidence);
            }
        }
    }
    let facts: Vec<(String, Vec<String>, f64)> = facts_from_triples(&abox)
        .into_iter()
        .map(|(predicate_key, args, confidence)| {
            let own = confidence_of
                .get(&(predicate_key.clone(), args.clone()))
                .copied()
                .unwrap_or(confidence);
            (predicate_key, args, own)
        })
        .collect();
    let result = reason_facts(&ontology, &facts, &RuleSet::new());
    let (fact_predicate, fact_args) = facts_from_triples(std::slice::from_ref(&triple))
        .into_iter()
        .next()
        .map(|(predicate_key, args, _)| (predicate_key, args))
        .ok_or_else(not_found)?;
    let derived = result
        .derived
        .iter()
        .any(|(p, a, _)| *p == fact_predicate && *a == fact_args);
    if !derived {
        return Err(not_found());
    }
    let confidence = result
        .facts
        .iter()
        .find(|(p, a, _)| *p == fact_predicate && *a == fact_args)
        .map(|(_, _, confidence)| *confidence)
        .ok_or_else(not_found)?;
    let proof = result
        .derivations
        .proof(&fact_predicate, &fact_args)
        .map(|proof| prune(proof, 1, request.max_depth));
    let mut sources = Vec::new();
    if let Some(proof) = &proof {
        let mut found = Vec::new();
        leaves(proof, &mut found);
        for leaf in found {
            let Some(fact) = triple_of_fact(&leaf.predicate, &leaf.args) else {
                continue;
            };
            if let Some(node) = provenance_of(&fact) {
                sources.extend(sources_of(core, &node, visible));
            }
        }
    }
    sources.sort_by(|a, b| a.claim_id.cmp(&b.claim_id));
    sources.dedup_by(|a, b| a.claim_id == b.claim_id);
    Ok(FactExplanation {
        status: FactStatus::Entailed,
        confidence,
        sources,
        proof,
        link: None,
    })
}

/// The ontology triples of a proposal as the staging graph holds them.
pub fn staged_tbox(node: &serde_json::Value) -> Vec<Triple> {
    node.get("triples")
        .cloned()
        .and_then(|value| serde_json::from_value::<Vec<TripleWire>>(value).ok())
        .map(|wires| {
            wires
                .iter()
                .filter_map(|wire| triple_of(wire).ok())
                .collect()
        })
        .unwrap_or_default()
}
