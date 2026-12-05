//! Ontology-validated admission of extracted facts (MEDULLA-INGEST-WORKER-R921.2 to R921.4).
#![cfg(all(feature = "blob", feature = "decide"))]

#[path = "ontology_support/mod.rs"]
mod ontology_support;

use std::collections::BTreeMap;

use medulla_graph_core::graph::GraphCore;
use medulla_h_ingest_repository::source_ingestion::facts::FactAdmission;
use medulla_protocol_types::protocol::Method;
use ontology_support::{admit, apply, fact, NS};

/// Hold `turtle` in `core` as the already admitted data.
fn hold(core: &GraphCore, turtle: &str) {
    let triples = medulla_rdf::mapping::parse_turtle(&format!(
        "@prefix ex: <{NS}> . @prefix rdfs: <http://www.w3.org/2000/01/rdf-schema#> . {turtle}"
    ))
    .unwrap();
    medulla_rdf::mapping::load_triples(
        core,
        &mut medulla_rdf::mapping::IriStore::default(),
        "held",
        triples,
    )
    .unwrap();
}

fn node_types(admission: &FactAdmission) -> Vec<String> {
    admission
        .methods
        .iter()
        .filter_map(|method| match method {
            Method::AddNode {
                properties_msgpack, ..
            } => medulla_types::msgpack::decode_property_value(properties_msgpack).ok(),
            _ => None,
        })
        .filter_map(|node| node.get("type")?.as_str().map(str::to_string))
        .collect()
}

fn rejected_codes(admission: &FactAdmission) -> BTreeMap<String, u64> {
    admission.report.admission.rejected.clone()
}

// spec: MEDULLA-INGEST-WORKER-R921.2
/// Verifies MEDULLA-INGEST-WORKER-R921.2: a predicate or class the ontology does not declare and a
/// literal that does not parse as its datatype are rejected with their reason, and the valid fact
/// of the same batch is still admitted.
#[test]
fn out_of_ontology_terms_and_bad_literals_reject() {
    let core = GraphCore::new();
    let admission = admit(
        &core,
        vec![
            fact(serde_json::json!({
                "subject": "Ada", "subject_class": "Woman",
                "predicate": "age", "object": "36",
                "object_kind": {"kind": "literal", "datatype": "http://www.w3.org/2001/XMLSchema#integer"}
            })),
            fact(serde_json::json!({
                "subject": "Ada", "subject_class": "Woman",
                "predicate": "worksAt", "object": "Acme"
            })),
            fact(serde_json::json!({
                "subject": "Rex", "subject_class": "Dog",
                "predicate": "hasChild", "object": "Ada"
            })),
            fact(serde_json::json!({
                "subject": "Ada", "subject_class": "Woman",
                "predicate": "age", "object": "thirty",
                "object_kind": {"kind": "literal", "datatype": "http://www.w3.org/2001/XMLSchema#integer"}
            })),
        ],
    )
    .unwrap();
    assert_eq!(admission.admitted, 1, "{:?}", admission.report);
    let codes = rejected_codes(&admission);
    assert_eq!(codes.get("OUT_OF_ONTOLOGY"), Some(&2), "{codes:?}");
    assert_eq!(codes.get("DATATYPE_INVALID"), Some(&1), "{codes:?}");
}

// spec: MEDULLA-INGEST-WORKER-R921.3
/// Verifies MEDULLA-INGEST-WORKER-R921.3: against held data, a candidate that would break the
/// spouse shape and one that would make a woman a man are rejected, the held data is untouched,
/// and a consistent candidate of the same batch is admitted.
#[test]
fn shape_and_consistency_conflicts_keep_existing_data() {
    let core = GraphCore::new();
    hold(
        &core,
        "ex:Ada a ex:Woman ; rdfs:label \"Ada\" ; ex:marriedTo ex:Bob . \
         ex:Bob a ex:Man ; rdfs:label \"Bob\" .",
    );
    let before = core.version();
    let admission = admit(
        &core,
        vec![
            // A second spouse breaks `sh:maxCount 1` on `marriedTo`.
            fact(serde_json::json!({
                "subject": "Ada", "subject_class": "Woman",
                "predicate": "marriedTo", "object": "Carl", "object_class": "Man"
            })),
            // Ada is held as a Woman; typing her a Man contradicts `owl:disjointWith`.
            fact(serde_json::json!({
                "subject": "Ada", "subject_class": "Man",
                "predicate": "age", "object": "36",
                "object_kind": {"kind": "literal", "datatype": "http://www.w3.org/2001/XMLSchema#integer"}
            })),
            // Consistent: Bob has a parent.
            fact(serde_json::json!({
                "subject": "Bob", "subject_class": "Man",
                "predicate": "hasParent", "object": "Dora", "object_class": "Woman"
            })),
        ],
    )
    .unwrap();
    let codes = rejected_codes(&admission);
    assert_eq!(codes.get("SHAPE_VIOLATION"), Some(&1), "{codes:?}");
    assert_eq!(codes.get("INCONSISTENT"), Some(&1), "{codes:?}");
    assert_eq!(admission.admitted, 1, "{:?}", admission.report);
    assert_eq!(core.version(), before, "admission writes only methods");
}

// spec: MEDULLA-INGEST-WORKER-R921.4
/// Verifies MEDULLA-INGEST-WORKER-R921.4: the admitted triples, their provenance nodes and the
/// rejected candidates are all methods of one admission, so they commit in one envelope.
#[test]
fn admitted_triples_and_rejections_share_one_envelope() {
    let core = GraphCore::new();
    let admission = admit(
        &core,
        vec![
            fact(serde_json::json!({
                "subject": "Bob", "subject_class": "Man",
                "predicate": "hasParent", "object": "Dora", "object_class": "Woman"
            })),
            fact(serde_json::json!({
                "subject": "Bob", "subject_class": "Man",
                "predicate": "worksAt", "object": "Acme"
            })),
        ],
    )
    .unwrap();
    let types = node_types(&admission);
    assert!(types.iter().any(|t| t == "FactProvenance"), "{types:?}");
    assert!(types.iter().any(|t| t == "RejectedCandidate"), "{types:?}");
    assert_eq!(admission.report.rejected, 1);
    let rejected: Vec<_> = admission
        .report
        .entries
        .iter()
        .filter(|unit| {
            unit.outcome == medulla_ingestion_types::extracted_fact::FactOutcome::Rejected
        })
        .collect();
    assert_eq!(rejected.len(), 1);
    assert_eq!(rejected[0].detail, "OUT_OF_ONTOLOGY");
    // Every node written takes a policy record in the same envelope.
    let written: Vec<&String> = admission
        .methods
        .iter()
        .filter_map(|method| match method {
            Method::AddNode { node_id, .. } => Some(node_id),
            _ => None,
        })
        .collect();
    assert!(!written.is_empty());
    for id in &written {
        assert!(admission.node_ids.contains(id), "{id} has no policy record");
    }
    // Committed, the rejection is a node of the graph that names its reason.
    apply(&core, &admission.methods);
    let rejected_id = written
        .iter()
        .find(|id| id.starts_with("rejected_candidate:"))
        .expect("a rejected candidate node");
    let node = medulla_types::msgpack::decode_property_value(
        &core.get_node_properties(rejected_id).unwrap(),
    )
    .unwrap();
    assert_eq!(node["reason_code"], "OUT_OF_ONTOLOGY");
    // Every admitted triple (type, label and property) has its own provenance node.
    let mut provenance_predicates = std::collections::BTreeSet::new();
    let mut provenance_count = 0;
    for id in written
        .iter()
        .filter(|id| id.starts_with("fact_provenance:"))
    {
        let node =
            medulla_types::msgpack::decode_property_value(&core.get_node_properties(id).unwrap())
                .unwrap();
        provenance_count += 1;
        provenance_predicates.insert(node["predicate"].as_str().unwrap().to_string());
    }
    assert!(provenance_count >= 5, "{provenance_count}");
    for expected in [
        "http://www.w3.org/1999/02/22-rdf-syntax-ns#type",
        "http://www.w3.org/2000/01/rdf-schema#label",
        "http://example.org/family#hasParent",
    ] {
        assert!(
            provenance_predicates.contains(expected),
            "{provenance_predicates:?}"
        );
    }
}
