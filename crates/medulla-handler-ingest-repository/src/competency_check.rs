//! Competency checks of a proposed ontology over a sample extraction
//! (MEDULLA-INGEST-WORKER-R002.13).
//!
//! A question is a typed claim about an ontology: "this proposal can answer this". The verdict is
//! computed, never asserted. A question that needs a term the proposal does not declare is
//! `Unanswerable` and its query does not run; any other question runs over the staging graph that
//! holds the sample extraction, through the one SPARQL evaluator of `Method::Sparql`, and its rows
//! are checked against the expectation.

use std::collections::{BTreeMap, BTreeSet};

use medulla_graph_core::graph::{GraphCore, GraphView};
use medulla_ingestion_types::competency_check::{
    CompetencyCheckRequest, CqExpect, CqResult, CqRow, CqVerdict, MAX_VERDICT_ROWS,
};
use medulla_ingestion_types::extracted_fact::{TripleWire, FACT_PROVENANCE_NODE_TYPE};
use medulla_method_contract::contract::{Digest256, EngineErrorCode, ServerErrorCode};
use medulla_rdf::sparql::{execute, Dataset, Projection};
use medulla_rdf_update::sparql::shape::{query_shape, QueryForm, ShapeError};
use medulla_types::ontology_base::CORE_NAMESPACE;

const VOCABULARIES: [&str; 5] = [
    "http://www.w3.org/1999/02/22-rdf-syntax-ns#",
    "http://www.w3.org/2000/01/rdf-schema#",
    "http://www.w3.org/2002/07/owl#",
    "http://www.w3.org/2001/XMLSchema#",
    CORE_NAMESPACE,
];

const RDF_TYPE: &str = "http://www.w3.org/1999/02/22-rdf-syntax-ns#type";
const DECLARING: [&str; 3] = [
    "http://www.w3.org/2002/07/owl#Class",
    "http://www.w3.org/2002/07/owl#ObjectProperty",
    "http://www.w3.org/2002/07/owl#DatatypeProperty",
];

/// A check refusal: the wire code and its detail. Nothing was written.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CheckRefusal {
    /// The wire code.
    pub code: String,
    /// The detail.
    pub detail: String,
}

impl CheckRefusal {
    /// The wire error text `CODE: detail`.
    pub fn message(&self) -> String {
        format!("{}: {}", self.code, self.detail)
    }
}

fn refusal(code: &str, detail: impl Into<String>) -> CheckRefusal {
    CheckRefusal {
        code: code.to_string(),
        detail: detail.into(),
    }
}

/// The IRIs a proposal declares: the subjects of its class and property declarations.
pub fn declared_terms(proposal: &[TripleWire]) -> BTreeSet<String> {
    proposal
        .iter()
        .filter(|triple| {
            triple.predicate == RDF_TYPE && DECLARING.contains(&triple.object.as_str())
        })
        .map(|triple| triple.subject.clone())
        .collect()
}

fn digest_of(sparql: &str) -> Result<String, CheckRefusal> {
    Digest256::framed(b"eg/competency-query", &[sparql.as_bytes()])
        .map(|digest| digest.to_hex())
        .map_err(|error| refusal(EngineErrorCode::InvalidArgument.as_str(), error))
}

fn comparable(text: &str) -> &str {
    text.trim_matches(['<', '>'])
}

fn meets(expect: &CqExpect, rows: &[CqRow]) -> bool {
    match expect {
        CqExpect::NonEmpty => !rows.is_empty(),
        CqExpect::AtLeast { rows: least } => rows.len() >= *least as usize,
        CqExpect::Contains { bindings } => bindings.iter().all(|wanted| {
            rows.iter().any(|row| {
                wanted.iter().all(|(variable, value)| {
                    row.get(variable)
                        .is_some_and(|found| comparable(found) == comparable(value))
                })
            })
        }),
    }
}

/// The `provenance_key` of every fact whose subject or object is `iri`, read from the staging
/// graph's `FactProvenance` nodes (MEDULLA-INGEST-WORKER-R701.3).
fn evidence_index(core: &GraphCore) -> BTreeMap<String, BTreeSet<String>> {
    let mut index: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for (_, blob) in core.get_nodes_by_label(FACT_PROVENANCE_NODE_TYPE, 0) {
        let Ok(node) = medulla_types::msgpack::decode_property_value(&blob) else {
            continue;
        };
        let keys: Vec<String> = node
            .get("provenance_keys")
            .and_then(serde_json::Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(|key| key.as_str().map(str::to_string))
            .collect();
        for side in ["subject", "object"] {
            if let Some(term) = node.get(side).and_then(serde_json::Value::as_str) {
                index
                    .entry(comparable(term).to_string())
                    .or_default()
                    .extend(keys.iter().cloned());
            }
        }
    }
    index
}

/// Check every question of `request`: parse them all first (a malformed one refuses the call
/// before any read), then give each its verdict. `core` is the staging graph, `view` its reading
/// snapshot and `declared` the terms of the proposal.
pub fn check_competency(
    request: &CompetencyCheckRequest,
    declared: &BTreeSet<String>,
    core: &GraphCore,
    view: &GraphView,
) -> Result<Vec<CqResult>, CheckRefusal> {
    request
        .validate()
        .map_err(|detail| refusal(EngineErrorCode::InvalidArgument.as_str(), detail))?;
    let mut shapes = Vec::with_capacity(request.questions.len());
    for question in &request.questions {
        let shape = query_shape(&question.sparql).map_err(|error| {
            let detail = match error {
                ShapeError::Parse(message) => message,
                ShapeError::Update => "an update is not a SELECT".to_string(),
                ShapeError::Unsupported(message) => message,
            };
            refusal(
                ServerErrorCode::CqQueryInvalid.as_str(),
                format!("question {}: {detail}", question.id),
            )
        })?;
        if shape.form != QueryForm::Select {
            return Err(refusal(
                ServerErrorCode::CqQueryInvalid.as_str(),
                format!(
                    "question {}: only SELECT is a competency query",
                    question.id
                ),
            ));
        }
        shapes.push(shape);
    }
    let dataset = Dataset::new(view, Vec::new());
    let evidence = evidence_index(core);
    let graph_version = core.version();
    let mut results = Vec::with_capacity(shapes.len());
    for (question, shape) in request.questions.iter().zip(&shapes) {
        let missing: Vec<String> = shape
            .predicates
            .iter()
            .chain(shape.classes.iter())
            .filter(|term| {
                !declared.contains(*term)
                    && !VOCABULARIES
                        .iter()
                        .any(|vocabulary| term.starts_with(vocabulary))
            })
            .cloned()
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect();
        if !missing.is_empty() {
            results.push(CqResult {
                question_id: question.id.clone(),
                verdict: CqVerdict::Unanswerable {
                    missing_terms: missing,
                },
                query_digest: String::new(),
                graph_version,
            });
            continue;
        }
        let outcome =
            execute(&dataset, &question.sparql, &Projection::raw(), None).map_err(|error| {
                refusal(
                    ServerErrorCode::CqQueryInvalid.as_str(),
                    format!("question {}: {error}", question.id),
                )
            })?;
        let table = outcome.into_table();
        let (variables, solutions) = table.to_text_rows();
        let all_rows: Vec<CqRow> = solutions
            .into_iter()
            .map(|row| {
                variables
                    .iter()
                    .cloned()
                    .zip(row)
                    .filter_map(|(variable, cell)| cell.map(|text| (variable, text)))
                    .collect()
            })
            .collect();
        let verdict = if all_rows.is_empty() {
            CqVerdict::Empty
        } else if meets(&question.expect, &all_rows) {
            let mut keys: BTreeSet<String> = BTreeSet::new();
            for row in all_rows.iter().take(MAX_VERDICT_ROWS) {
                for value in row.values() {
                    if let Some(found) = evidence.get(comparable(value)) {
                        keys.extend(found.iter().cloned());
                    }
                }
            }
            CqVerdict::Answered {
                rows: all_rows.into_iter().take(MAX_VERDICT_ROWS).collect(),
                evidence: keys.into_iter().collect(),
            }
        } else {
            CqVerdict::ExpectationMissed {
                rows: all_rows.into_iter().take(MAX_VERDICT_ROWS).collect(),
            }
        };
        results.push(CqResult {
            question_id: question.id.clone(),
            verdict,
            query_digest: digest_of(&question.sparql)?,
            graph_version,
        });
    }
    Ok(results)
}
