//! Shared fixtures of the ontology admission and explanation tests: the family ontology, its
//! shapes, and the production admission entry the batch route calls.
#![cfg(all(feature = "blob", feature = "decide"))]

use std::collections::BTreeMap;
use std::sync::Arc;

use medulla_graph_core::graph::GraphCore;
use medulla_graph_schema_sources::{GraphSchemaSource, GraphSchemaSources, SchemaSourceOrigin};
use medulla_handler_ingest_source::source_ingestion::facts::{
    admission_radius, admit_ontology_facts, build_grounding_cache, focus_reader, ontology_inputs,
    DecodedFacts, FactAdmission, GroundingInputs, OntologyAdmit,
};
use medulla_handler_ingest_source::source_ingestion::ontology_admission::OntologyContext;
use medulla_ingestion_types::extracted_fact::{
    AdmissionMode, ExtractedFact, ExtractionProvenance, FactBatch,
};
use medulla_protocol_types::protocol::Method;

pub const FAMILY: &str = include_str!("../../../../tests/fixtures/ontology/family.ttl");
pub const NS: &str = "http://example.org/family#";

pub fn sources() -> GraphSchemaSources {
    let shapes = FAMILY
        .lines()
        .skip_while(|line| !line.starts_with("ex:SpouseShape"))
        .collect::<Vec<_>>()
        .join("\n");
    let prefixes: String = FAMILY
        .lines()
        .filter(|line| line.starts_with("@prefix"))
        .collect::<Vec<_>>()
        .join("\n");
    let mut sources = GraphSchemaSources::default();
    let source = GraphSchemaSource::new(
        SchemaSourceOrigin::Admin {
            name: "family".to_string(),
        },
        Some(Arc::from(format!("{prefixes}\n{shapes}"))),
        Some(Arc::from(FAMILY)),
        0,
    )
    .unwrap();
    sources
        .attach_dynamic("admin:family".to_string(), source)
        .unwrap();
    sources
}

pub fn provenance() -> ExtractionProvenance {
    ExtractionProvenance {
        extractor: "extractor".into(),
        model_id: "model".into(),
        model_revision: "1".into(),
        prompt_digest: "a".repeat(64),
        slice_digest: "b".repeat(64),
    }
}

pub fn fact(value: serde_json::Value) -> ExtractedFact {
    let mut base = serde_json::json!({
        "evidence": {"source_ref": "doc:1", "start": 0, "end": 10},
        "confidence": 0.9,
    });
    base.as_object_mut()
        .unwrap()
        .extend(value.as_object().unwrap().clone());
    serde_json::from_value(base).unwrap()
}

pub fn decoded(facts: Vec<ExtractedFact>) -> DecodedFacts {
    DecodedFacts {
        batch: FactBatch {
            facts,
            admission: AdmissionMode::Ontology,
            provenance: Some(provenance()),
            ..FactBatch::default()
        },
        rejected: Vec::new(),
    }
}

/// Mentions resolve to `ex:<name>` so the held data and the facts name the same entities.
pub fn resolve(_class: &str, name: &str) -> Option<String> {
    Some(format!("{NS}{name}"))
}

pub fn admit(core: &GraphCore, facts: Vec<ExtractedFact>) -> Result<FactAdmission, String> {
    admit_counting(core, facts).map(|(admission, _)| admission)
}

/// [`admit`], with the number of held triples the admission read.
pub fn admit_counting(
    core: &GraphCore,
    facts: Vec<ExtractedFact>,
) -> Result<(FactAdmission, usize), String> {
    let sources = sources();
    let inputs = ontology_inputs(&sources, None)?;
    let provenance = provenance();
    let radius = admission_radius(inputs.policy.as_ref());
    let read = std::cell::Cell::new(0);
    let focus = |additions: &[medulla_rdf::oxrdf::Triple]| {
        let held = focus_reader(core, additions, radius)?;
        read.set(read.get() + held.base.len());
        Ok(held)
    };
    let resolver = |class: &str, name: &str| resolve(class, name);
    let admit = OntologyAdmit {
        graph: "graph",
        context: OntologyContext {
            tenant: "tenant",
            ontology: &inputs.ontology,
            vocabulary: &inputs.vocabulary,
            policy: inputs.policy.as_ref(),
            focus: &focus,
            resolve: &resolver,
            max_rounds: 4,
            reasoning_steps: 200_000,
        },
        provenance: &provenance,
        core,
    };
    let cache = build_grounding_cache(&[FAMILY])?;
    let held = BTreeMap::new();
    let held_pairs = BTreeMap::new();
    let admission = admit_ontology_facts(
        "tenant",
        &decoded(facts),
        &admit,
        &GroundingInputs {
            cache: &cache,
            held: &held,
            held_pairs: &held_pairs,
            min_shared: 3,
            chunk: None,
        },
    )?;
    Ok((admission, read.get()))
}

/// Apply the methods of an admission to `core`, as the committed envelope would.
pub fn apply(core: &GraphCore, methods: &[Method]) {
    for method in methods {
        match method {
            Method::AddNode {
                node_id,
                properties_msgpack,
            } => core.add_node(node_id.clone(), properties_msgpack.clone()),
            Method::AddEdge {
                source_id,
                target_id,
                properties_msgpack,
            } => core
                .add_edge(
                    source_id.clone(),
                    target_id.clone(),
                    properties_msgpack.clone(),
                )
                .unwrap(),
            _ => {}
        }
    }
}
