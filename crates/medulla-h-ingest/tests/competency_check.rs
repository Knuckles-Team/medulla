//! Competency checks over a sample extraction (MEDULLA-INGEST-WORKER-R002.13).
#![cfg(all(feature = "blob", feature = "decide"))]

#[path = "ontology_support/mod.rs"]
mod ontology_support;

use std::collections::BTreeMap;

use medulla_graph_core::graph::GraphCore;
use medulla_h_ingest_repository::competency_check::{check_competency, declared_terms};
use medulla_ingestion_types::competency_check::{
    CompetencyCheckRequest, CompetencyQuestion, CqExpect, CqVerdict,
};
use medulla_ingestion_types::extracted_fact::TripleWire;
use ontology_support::{admit, apply, fact, NS};

fn question(id: &str, sparql: &str, expect: CqExpect) -> CompetencyQuestion {
    CompetencyQuestion {
        id: id.to_string(),
        text: format!("question {id}"),
        sparql: sparql.to_string(),
        expect,
    }
}

fn request(questions: Vec<CompetencyQuestion>) -> CompetencyCheckRequest {
    CompetencyCheckRequest {
        proposal_id: "proposal".to_string(),
        sample_id: "sample".to_string(),
        questions,
    }
}

/// The proposal as the engine renders it: the family ontology as wire triples.
fn proposal() -> Vec<TripleWire> {
    let sources = ontology_support::sources();
    let inputs =
        medulla_h_ingest_repository::source_ingestion::facts::ontology_inputs(&sources, None)
            .unwrap();
    inputs
        .ontology
        .iter()
        .map(|triple| TripleWire {
            subject: triple
                .subject
                .to_string()
                .trim_matches(['<', '>'])
                .to_string(),
            predicate: triple.predicate.as_str().to_string(),
            object: triple
                .object
                .to_string()
                .trim_matches(['<', '>'])
                .to_string(),
            datatype: None,
        })
        .collect()
}

// spec: MEDULLA-INGEST-WORKER-R002.13
/// Verifies MEDULLA-INGEST-WORKER-R002.13: a question that needs a term the proposal does not
/// declare is Unanswerable and never runs; a question the sample extraction answers is Answered
/// with the span of the fact behind each row, carrying the executed query digest and the graph
/// version; a question with no matching row is Empty; a malformed question refuses the whole
/// check before any question runs.
#[test]
fn missing_terms_short_circuit_and_answers_cite_evidence() {
    // The staging graph holds the sample extraction.
    let staging = GraphCore::new();
    let admission = admit(
        &staging,
        vec![fact(serde_json::json!({
            "subject": "Bob", "subject_class": "Man",
            "predicate": "hasParent", "object": "Dora", "object_class": "Woman"
        }))],
    )
    .unwrap();
    apply(&staging, &admission.methods);
    let view = staging.analysis_snapshot();
    let declared = declared_terms(&proposal());

    let has_parent = format!("SELECT ?child WHERE {{ ?child <{NS}hasParent> ?parent }}");
    let results = check_competency(
        &request(vec![
            question("answered", &has_parent, CqExpect::NonEmpty),
            question(
                "missing",
                &format!("SELECT ?p WHERE {{ ?p <{NS}worksAt> ?o }}"),
                CqExpect::NonEmpty,
            ),
            question(
                "empty",
                &format!("SELECT ?p WHERE {{ ?p <{NS}marriedTo> ?o }}"),
                CqExpect::NonEmpty,
            ),
            question(
                "missed",
                &has_parent,
                CqExpect::Contains {
                    bindings: vec![BTreeMap::from([(
                        "child".to_string(),
                        format!("{NS}Nobody"),
                    )])],
                },
            ),
        ]),
        &declared,
        &staging,
        &view,
    )
    .unwrap();
    assert_eq!(results.len(), 4);

    let CqVerdict::Answered { rows, evidence } = &results[0].verdict else {
        panic!("answered: {:?}", results[0]);
    };
    assert_eq!(rows.len(), 1);
    assert_eq!(evidence, &vec!["doc:1#0-10".to_string()]);
    assert_eq!(results[0].query_digest.len(), 64);
    assert_eq!(results[0].graph_version, staging.version());

    let CqVerdict::Unanswerable { missing_terms } = &results[1].verdict else {
        panic!("missing: {:?}", results[1]);
    };
    assert_eq!(missing_terms, &vec![format!("{NS}worksAt")]);
    assert!(
        results[1].query_digest.is_empty(),
        "an unanswerable question never ran"
    );

    assert_eq!(results[2].verdict, CqVerdict::Empty);
    assert!(
        matches!(results[3].verdict, CqVerdict::ExpectationMissed { .. }),
        "{:?}",
        results[3]
    );

    // A malformed question refuses the whole check.
    let refusal = check_competency(
        &request(vec![
            question("good", &has_parent, CqExpect::NonEmpty),
            question("bad", "SELECT WHERE {", CqExpect::NonEmpty),
        ]),
        &declared,
        &staging,
        &view,
    )
    .unwrap_err();
    assert_eq!(refusal.code, "CQ_QUERY_INVALID");
}
