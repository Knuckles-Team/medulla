//! The served explanation of one fact (MEDULLA-INGEST-WORKER-R921.7).
#![cfg(all(feature = "blob", feature = "decide"))]

#[path = "ontology_support/mod.rs"]
mod ontology_support;

use medulla_graph_core::graph::GraphCore;
use medulla_h_ingest_repository::fact_explanation::explain_fact;
use medulla_ingestion_types::extracted_fact::FactOutcome;
use medulla_query_types::fact_explanation::{ExplainFactRequest, FactStatus};
use ontology_support::{admit, apply, fact, NS};

fn request(subject: &str, predicate: &str, object: &str) -> ExplainFactRequest {
    ExplainFactRequest {
        subject: format!("{NS}{subject}"),
        predicate: format!("{NS}{predicate}"),
        object: format!("{NS}{object}"),
        max_depth: 8,
    }
}

// spec: MEDULLA-INGEST-WORKER-R921.7
/// Verifies MEDULLA-INGEST-WORKER-R921.7: an asserted fact explains itself by its span, and an
/// entailed fact (the inverse of an asserted one) carries a proof whose leaf resolves to the same
/// span, with the asserted confidence; a fact the graph neither asserts nor entails is refused.
#[test]
fn entailed_fact_proof_leaves_resolve_to_spans() {
    let core = GraphCore::new();
    // The document the span points into.
    core.add_node(
        "doc:1".to_string(),
        rmp_serde::to_vec_named(&serde_json::json!({
            "type": "Document",
            "text": "Bob's mother is Dora."
        }))
        .unwrap(),
    );
    let admission = admit(
        &core,
        vec![fact(serde_json::json!({
            "subject": "Bob", "subject_class": "Man",
            "predicate": "hasParent", "object": "Dora", "object_class": "Woman",
            "confidence": 0.8
        }))],
    )
    .unwrap();
    assert!(admission
        .report
        .entries
        .iter()
        .all(|unit| unit.outcome != FactOutcome::Rejected));
    apply(&core, &admission.methods);

    let sources = ontology_support::sources();
    let inputs =
        medulla_h_ingest_repository::source_ingestion::facts::ontology_inputs(&sources, None)
            .unwrap();
    let visible = |_: &str| true;

    let asserted = explain_fact(
        &request("Bob", "hasParent", "Dora"),
        "graph",
        &core,
        &inputs.ontology,
        &visible,
    )
    .unwrap();
    assert_eq!(asserted.status, FactStatus::Asserted);
    assert!((asserted.confidence - 0.8).abs() < 1e-9);
    assert_eq!(asserted.sources.len(), 1);
    assert_eq!(asserted.sources[0].span, "0..10");
    assert_eq!(asserted.sources[0].excerpt, "Bob's moth");

    let entailed = explain_fact(
        &request("Dora", "hasChild", "Bob"),
        "graph",
        &core,
        &inputs.ontology,
        &visible,
    )
    .unwrap();
    assert_eq!(entailed.status, FactStatus::Entailed);
    assert!(
        (entailed.confidence - 0.8).abs() < 1e-9,
        "{}",
        entailed.confidence
    );
    assert!(entailed.proof.is_some());
    assert_eq!(entailed.sources.len(), 1, "{:?}", entailed.sources);
    assert_eq!(entailed.sources[0].span, "0..10");
    assert_eq!(entailed.sources[0].excerpt, "Bob's moth");

    // A hidden source is absent and never named.
    let hidden = explain_fact(
        &request("Dora", "hasChild", "Bob"),
        "graph",
        &core,
        &inputs.ontology,
        &|id: &str| id != "doc:1",
    )
    .unwrap();
    assert!(hidden.sources.is_empty());

    let missing = explain_fact(
        &request("Dora", "marriedTo", "Bob"),
        "graph",
        &core,
        &inputs.ontology,
        &visible,
    )
    .unwrap_err();
    assert_eq!(missing.code, "FACT_NOT_FOUND");
}
