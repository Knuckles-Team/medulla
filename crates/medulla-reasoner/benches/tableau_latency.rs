//! Release bench: an interactive reasoning call over a small input, merged with the
//! shipped core ontology, answers in at most one second.
//!
//! The bound is the product requirement of `MEDULLA-FEDERATED-QUERY-R010.2` (an
//! interactive call), declared before and independent of any measurement.

use std::time::{Duration, Instant};

use medulla_graph_core::graph::{GraphCore, GraphView};
use medulla_rdf::mapping::parse_turtle;

/// The declared bound of `MEDULLA-FEDERATED-QUERY-R010.2`.
const INTERACTIVE_BOUND: Duration = Duration::from_secs(1);

const INPUT_TBOX: &str = r#"
@prefix ex:  <http://example.org/> .
@prefix owl: <http://www.w3.org/2002/07/owl#> .
@prefix rdfs:<http://www.w3.org/2000/01/rdf-schema#> .
ex:Paper rdfs:subClassOf [ a owl:Restriction ; owl:onProperty ex:about ; owl:someValuesFrom ex:Topic ] .
[ a owl:Restriction ; owl:onProperty ex:about ; owl:someValuesFrom ex:Topic ] rdfs:subClassOf ex:ScholarlyWork .
ex:Article rdfs:subClassOf ex:Paper .
"#;

fn view(individuals: &[(&str, &str)]) -> GraphView {
    let core = GraphCore::new();
    for (id, class) in individuals {
        let blob = rmp_serde::to_vec_named(&serde_json::json!({
            "type": class,
            "confidence": 1.0,
            "last_access": 1_000_000u64,
        }))
        .expect("a node blob encodes");
        core.add_node((*id).to_string(), blob);
    }
    core.analysis_snapshot()
}

/// The first write in a server process classifies the core terminology once.
fn first_write_classification() {
    let core = view(&[]);
    let ontology = medulla_reasoner::owl::tbox_triples_from_view(&core);
    let started = Instant::now();
    let result = medulla_reasoner::tableau::reason_dl_terminology(&ontology);
    let elapsed = started.elapsed();
    println!(
        "core terminology classification: {elapsed:?} ({} classes)",
        result.subsumers.len()
    );
    assert!(result.consistent, "the shipped core ontology is consistent");
    assert!(
        elapsed <= INTERACTIVE_BOUND,
        "classifying the core terminology took {elapsed:?}, over the {INTERACTIVE_BOUND:?} bound"
    );
}

fn main() {
    first_write_classification();
    let tbox = parse_turtle(INPUT_TBOX).expect("the input axioms parse");
    let graph = view(&[
        ("<http://example.org/p1>", "<http://example.org/Paper>"),
        ("<http://example.org/p2>", "<http://example.org/Article>"),
        ("<http://example.org/p3>", "<http://example.org/Topic>"),
    ]);
    let started = Instant::now();
    let reasoner = medulla_reasoner::owl::OwlReasoner::default();
    let result = medulla_reasoner::owl::reason_distributed_weighted(
        &reasoner,
        &medulla_reasoner::owl::WeightedReasonRequest {
            views: &[&graph],
            extra_ontology_triples: &tbox,
            now: 1_000_000,
            half_life: 30.0,
            class_base: "http://example.org/",
            target_class: "",
            min_confidence: 0.0,
        },
    )
    .expect("the reasoning call completes");
    let elapsed = started.elapsed();
    println!(
        "interactive reasoning call: {elapsed:?} ({} subclass edges)",
        result.subclasses.len()
    );
    assert!(
        elapsed <= INTERACTIVE_BOUND,
        "an interactive reasoning call took {elapsed:?}, over the {INTERACTIVE_BOUND:?} bound"
    );
}
