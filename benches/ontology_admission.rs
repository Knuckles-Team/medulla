//! Ontology-validated admission at batch size (MEDULLA-INGEST-WORKER-R921.9).
//!
//! Nightly bench group `ingest/ontology_admission`: `admit_ontology_facts` over 1,024 facts
//! against a graph holding 100,000 triples. Budget per batch: p50 below 40 ms, p99 below 200 ms;
//! peak resident memory (`VmHWM`) below 128 MiB. The run exits non-zero when a budget is
//! exceeded. A service level, not a pull request gate.
//!
// spec: MEDULLA-INGEST-WORKER-R921.9
//!
//! Run: cargo bench --bench ontology_admission --features blob,decide,rdf

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use medulla_graph_core::graph::GraphCore;
use medulla_graph_schema_sources::{GraphSchemaSource, GraphSchemaSources, SchemaSourceOrigin};
use medulla_handler_ingest_source::source_ingestion::facts::{
    admission_radius, admit_ontology_facts, build_grounding_cache, focus_reader, ontology_inputs,
    DecodedFacts, GroundingInputs, OntologyAdmit,
};
use medulla_handler_ingest_source::source_ingestion::ontology_admission::OntologyContext;
use medulla_ingestion_types::extracted_fact::{
    AdmissionMode, ExtractedFact, ExtractionProvenance, FactBatch,
};

const NS: &str = "http://example.org/family#";
const RUNS: usize = 10;
const FACTS: usize = 1_024;
const HELD_TRIPLES: usize = 100_000;
const BUDGET_P50: Duration = Duration::from_millis(40);
const BUDGET_P99: Duration = Duration::from_millis(200);
const BUDGET_MIB: f64 = 128.0;

const ONTOLOGY: &str = "
@prefix rdfs: <http://www.w3.org/2000/01/rdf-schema#> .
@prefix owl: <http://www.w3.org/2002/07/owl#> .
@prefix ex: <http://example.org/family#> .
ex:Person a owl:Class ; rdfs:label \"Person\" .
ex:Man a owl:Class ; rdfs:label \"Man\" ; rdfs:subClassOf ex:Person .
ex:Woman a owl:Class ; rdfs:label \"Woman\" ; rdfs:subClassOf ex:Person ; owl:disjointWith ex:Man .
ex:hasParent a owl:ObjectProperty ; rdfs:domain ex:Person ; rdfs:range ex:Person ;
    owl:inverseOf ex:hasChild .
ex:hasChild a owl:ObjectProperty ; rdfs:domain ex:Person ; rdfs:range ex:Person .
";

fn high_water_mib() -> f64 {
    std::fs::read_to_string("/proc/self/status")
        .ok()
        .and_then(|status| {
            status
                .lines()
                .find(|line| line.starts_with("VmHWM:"))
                .and_then(|line| line.split_whitespace().nth(1)?.parse::<f64>().ok())
        })
        .map_or(0.0, |kib| kib / 1024.0)
}

fn fact(child: usize, parent: usize) -> ExtractedFact {
    serde_json::from_value(serde_json::json!({
        "subject": format!("Child {child}"),
        "subject_class": "Man",
        "predicate": "hasParent",
        "object": format!("Parent {parent}"),
        "object_class": "Woman",
        "evidence": {"source_ref": "doc:bench", "start": child as u64 * 32, "end": child as u64 * 32 + 20},
        "confidence": 0.9
    }))
    .expect("bench facts are valid")
}

fn main() {
    let mut sources = GraphSchemaSources::default();
    sources
        .attach_dynamic(
            "admin:family".to_string(),
            GraphSchemaSource::new(
                SchemaSourceOrigin::Admin {
                    name: "family".to_string(),
                },
                None,
                Some(Arc::from(ONTOLOGY)),
                0,
            )
            .expect("bench source"),
        )
        .expect("bench source attaches");
    let inputs = ontology_inputs(&sources, None).expect("bench ontology admits");

    // The held graph: 100,000 `hasParent` triples among 50,000 held people.
    let core = GraphCore::new();
    let held: Vec<_> = (0..HELD_TRIPLES)
        .map(|n| {
            let triple = format!(
                "<{NS}Held{}> <{NS}hasParent> <{NS}Held{}> .",
                n % 50_000,
                (n * 7 + 1) % 50_000
            );
            medulla_rdf::mapping::parse_turtle(&triple)
                .expect("bench triple parses")
                .remove(0)
        })
        .collect();
    medulla_rdf::mapping::load_triples(
        &core,
        &mut medulla_rdf::mapping::IriStore::default(),
        "held",
        held,
    )
    .expect("bench graph loads");

    let provenance = ExtractionProvenance {
        extractor: "bench".into(),
        model_id: "model".into(),
        model_revision: "1".into(),
        prompt_digest: "a".repeat(64),
        slice_digest: "b".repeat(64),
    };
    let decoded = DecodedFacts {
        batch: FactBatch {
            facts: (0..FACTS).map(|n| fact(n, n % 128)).collect(),
            admission: AdmissionMode::Ontology,
            provenance: Some(provenance.clone()),
            ..FactBatch::default()
        },
        rejected: Vec::new(),
    };
    let cache = build_grounding_cache(&[ONTOLOGY]).expect("bench ontology parses");
    let radius = admission_radius(inputs.policy.as_ref());
    let focus = |additions: &[medulla_rdf::oxrdf::Triple]| focus_reader(&core, additions, radius);
    let resolve = |_: &str, _: &str| None;
    let admit = OntologyAdmit {
        graph: "bench",
        context: OntologyContext {
            tenant: "tenant:bench",
            ontology: &inputs.ontology,
            vocabulary: &inputs.vocabulary,
            policy: inputs.policy.as_ref(),
            focus: &focus,
            resolve: &resolve,
            max_rounds: 4,
            reasoning_steps: 200_000,
        },
        provenance: &provenance,
        core: &core,
    };
    let held = BTreeMap::new();
    let held_pairs = BTreeMap::new();
    let mut samples = Vec::with_capacity(RUNS);
    for _ in 0..RUNS {
        let started = Instant::now();
        let admission = admit_ontology_facts(
            "tenant:bench",
            &decoded,
            &admit,
            &GroundingInputs {
                cache: &cache,
                held: &held,
                held_pairs: &held_pairs,
                min_shared: 2,
                chunk: None,
            },
        )
        .expect("bench facts admit");
        samples.push(started.elapsed());
        assert_eq!(admission.admitted as usize, FACTS);
    }
    samples.sort();
    let p50 = samples[samples.len() / 2];
    let p99 = samples[(samples.len() * 99 / 100).min(samples.len() - 1)];
    let peak = high_water_mib();
    println!(
        "ingest/ontology_admission p50 = {p50:?} (budget {BUDGET_P50:?}) p99 = {p99:?} (budget {BUDGET_P99:?}) peak_mib = {peak:.1} (budget {BUDGET_MIB})"
    );
    assert!(p50 < BUDGET_P50, "p50 {p50:?} exceeds {BUDGET_P50:?}");
    assert!(p99 < BUDGET_P99, "p99 {p99:?} exceeds {BUDGET_P99:?}");
    assert!(
        peak < BUDGET_MIB,
        "peak {peak:.1} MiB exceeds {BUDGET_MIB} MiB"
    );
}
