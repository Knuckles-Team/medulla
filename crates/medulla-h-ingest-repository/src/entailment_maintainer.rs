//! The commit-time entailment maintainer of ontology-admitted batches
//! (MEDULLA-INGEST-WORKER-R921.6).
//!
//! R921.6 owes an `Ontology` batch's entailments a materialization the receipt then counts
//! (R921.8), and served SPARQL must answer them (MEDULLA-FEDERATED-QUERY-R748). Nothing
//! materialized them: the CDC reasoning cascade is opt-in and TBox-only, and the reasoning
//! projection materializes epistemic states, not RDF entailments. This is the maintainer the
//! receipt's contract names — after the admission commit it re-derives the ontology entailments
//! of the batch's focus nodes with the one rule reasoner `ExplainFact` reads
//! (`medulla_reasoner_datalog::rules`), and stores them where both readers look:
//!
//! * the receipt counts the `inferred_types` / `inferred_links` entries on the focus node blobs
//!   (`medulla_server_api::icv_guard::stored_entailment_count`), and
//! * served SPARQL reads the same keys (`Projection::node_type_objects` /
//!   `node_entailed_links`) — plus explicit edges: under the identity projection a derived
//!   `rdf:type` answers `a ?Class` only from an edge row, so each derived type also gets one,
//!   never a second row on a pair that already carries the asserted typing.
//!
//! Derived RELATION entailments are stored as `inferred_links` entries only — never as edges:
//! an edge would enter `export_focus_triples` (topology) and turn the entailed fact
//! `ExplainFact` re-derives into an asserted base fact, breaking its proof. A derived link over
//! a pair the graph already connects stays on the subject node, exactly as the reasoning
//! projection's connect-only materialization does.

use std::collections::HashSet;

use medulla_graph_core::graph::GraphCore;
use medulla_h_ingest_source::source_ingestion::facts::{
    ontology_inputs, OntologyInputs, STAGING_ONTOLOGY_NODE,
};
use medulla_rdf::mapping::{export_focus_triples, Focus};
use medulla_rdf::oxrdf::Triple;
use medulla_reasoner::owl::parse_ontology;
use medulla_reasoner_datalog::rules::{facts_from_triples, reason_facts, RuleSet};

const RDF_TYPE: &str = "http://www.w3.org/1999/02/22-rdf-syntax-ns#type";
/// The `inference_type` stamp of an entry this maintainer stored — the reasoning projection
/// stamps its own (`rust_datalog`); the two never mix on one node.
const INFERENCE_TYPE: &str = "ontology_admission";

/// Materialize the ontology entailments of the `focus` nodes (each a `<iri>` node id) into the
/// graph, and return how many entailment rows were stored. A graph whose ontology cannot be
/// read stores nothing: the receipt then reports the batch's entailments as they stand.
pub fn maintain_admitted_entailments(core: &GraphCore, focus: &[String]) -> usize {
    let Some(inputs) = admitted_ontology(core) else {
        return 0;
    };
    let mut abox: HashSet<Triple> = HashSet::new();
    // A focus node whose triples cannot be exported simply contributes none; the receipt
    // counts what the graph holds, not what the export could read.
    if let Ok(triples) = export_focus_triples(core, &Focus::of_nodes(focus)) {
        abox.extend(triples);
    }
    let abox: Vec<Triple> = abox.into_iter().collect();
    let mut all = inputs.ontology;
    all.extend(abox.iter().cloned());
    let ontology = parse_ontology(&all);
    let facts = facts_from_triples(&abox);
    let result = reason_facts(&ontology, &facts, &RuleSet::new());
    result
        .derived
        .iter()
        .map(|(predicate, args, _)| store_derived(core, predicate, args))
        .sum()
}

/// The ontology the graph's batches admit against (MEDULLA-INGEST-WORKER-R921.4): the tenant
/// ontology of the graph's schema sources, else the proposal a staging graph holds. A batch
/// admits against the proposal only when it carries the staging header, and a staging graph is
/// created from the proposal with no schema-source ontology — so the fallback fires on the
/// staging path exactly, and a graph with neither stores nothing.
fn admitted_ontology(core: &GraphCore) -> Option<OntologyInputs> {
    match ontology_inputs(&core.schema_sources(), None) {
        Ok(inputs) => Some(inputs),
        Err(_) => {
            let staged = core
                .get_node_properties(STAGING_ONTOLOGY_NODE)
                .and_then(|blob| medulla_types::msgpack::decode_property_value(&blob).ok())?;
            ontology_inputs(&core.schema_sources(), Some(&staged)).ok()
        }
    }
}

/// Store one derived fact: `1` when a row was stored, `0` when the graph already holds it or the
/// fact carries no resource the graph can store.
fn store_derived(core: &GraphCore, predicate: &str, args: &[String]) -> usize {
    match args {
        // A unary fact is a class membership: `C(s)`, the predicate carrying the class.
        [subject] => {
            let (Some(class), Some(subject)) = (resource_key(predicate), resource_key(subject))
            else {
                return 0;
            };
            let class_iri = bare_iri(&class);
            record_inferred_type(core, &subject, &class_iri)
                + record_type_edge(core, &subject, &class)
        }
        // A binary fact is a link: `p(s, o)`. Resource objects only — a literal object has no
        // node to link, and the predicate is stored bare, the shape the receipt's counter and
        // served SPARQL compare it in.
        [subject, object] => {
            let (Some(subject), Some(object)) = (resource_key(subject), resource_key(object))
            else {
                return 0;
            };
            let pred = bare_iri(predicate);
            record_inferred_link(core, &subject, &object, &pred)
        }
        _ => 0,
    }
}

/// The node key of a fact argument: an RDF-loaded id (`<iri>` / `_:bnode`) is a node; a literal
/// value has none.
fn resource_key(key: &str) -> Option<String> {
    (key.starts_with('<') || key.starts_with("_:")).then(|| key.to_string())
}

/// The bare IRI of a wrapped term key (`<iri>` → `iri`).
fn bare_iri(key: &str) -> String {
    key.strip_prefix('<')
        .and_then(|rest| rest.strip_suffix('>'))
        .unwrap_or(key)
        .to_string()
}

/// Record the derived class `class` (bare IRI) of `subject` under `inferred_types`, once.
fn record_inferred_type(core: &GraphCore, subject: &str, class: &str) -> usize {
    let mut stored = 0;
    update_node_properties(core, subject, |properties| {
        let types = properties
            .entry(medulla_graph_core::inference_keys::INFERRED_TYPES_KEY.to_string())
            .or_insert_with(|| serde_json::Value::Array(Vec::new()));
        if let serde_json::Value::Array(types) = types {
            let value = serde_json::Value::String(class.to_string());
            if !types.contains(&value) {
                types.push(value);
                stored += 1;
            }
        }
    });
    stored
}

/// Record the derived link `src -predicate-> tgt` on `src` under `inferred_links`, once — the
/// reasoning projection's connect-only shape (it never relabels or duplicates an edge).
fn record_inferred_link(core: &GraphCore, src: &str, tgt: &str, predicate: &str) -> usize {
    let entry = serde_json::json!({
        "predicate": predicate,
        "object": tgt,
        "inference_type": INFERENCE_TYPE,
    });
    let mut stored = 0;
    update_node_properties(core, src, |properties| {
        let links = properties
            .entry(medulla_graph_core::inference_keys::INFERRED_LINKS_KEY.to_string())
            .or_insert_with(|| serde_json::Value::Array(Vec::new()));
        if let serde_json::Value::Array(links) = links {
            if !links.contains(&entry) {
                links.push(entry.clone());
                stored += 1;
            }
        }
    });
    stored
}

/// One `rdf:type` edge row for a derived class, never a second row on a pair that already
/// carries the asserted typing (the reasoning projection's connect-only guard). The row stays
/// off the graph topology, so `export_focus_triples` — and with it `ExplainFact`'s
/// re-derivation — keeps seeing asserted facts alone, while served SPARQL reads the edge mirror
/// of `edge_properties` under the identity projection.
fn record_type_edge(core: &GraphCore, subject: &str, class: &str) -> usize {
    let held = core.get_edge_properties(subject, class).iter().any(|blob| {
        medulla_types::msgpack::decode_edge_relationship(blob).is_some_and(|rel| rel == RDF_TYPE)
    });
    if held {
        return 0;
    }
    match rmp_serde::to_vec_named(&serde_json::json!({ "relationship": RDF_TYPE })) {
        Ok(bytes) => {
            core.live()
                .edge_properties
                .entry((subject.to_string(), class.to_string()))
                .or_default()
                .push(std::sync::Arc::new(bytes));
            1
        }
        Err(_) => 0,
    }
}

/// Read/modify/write one node's decoded property object in place — the reasoning projection's
/// read-modify-write (`crates/medulla-reasoner-datalog/src/reasoning.rs`): a node whose blob is
/// absent, undecodable, not an object, or not re-encodable is left untouched.
fn update_node_properties(
    core: &GraphCore,
    node_id: &str,
    edit: impl FnOnce(&mut serde_json::Map<String, serde_json::Value>),
) {
    core.record_prior_image(node_id);
    let live = core.live();
    let Some(mut props_msgpack) = live.node_properties.get_mut(node_id) else {
        return;
    };
    let Ok(mut val) = medulla_types::msgpack::decode_property_value(props_msgpack.as_slice())
    else {
        return;
    };
    let Some(obj) = val.as_object_mut() else {
        return;
    };
    edit(obj);
    if let Ok(updated) = rmp_serde::to_vec_named(&val) {
        *props_msgpack = std::sync::Arc::new(updated);
    }
}
