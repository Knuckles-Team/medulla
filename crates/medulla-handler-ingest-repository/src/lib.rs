//! Layer: handlers.
//! medulla-handler-ingest-repository: method handlers (ingest).

/// The context read over stored knowledge atoms (MEDULLA-INGEST-WORKER-R003.3).
pub mod atom_context;

/// Producing-rung recording and overwrite resistance for ingest producers
/// (MEDULLA-DECISION-ENGINE-R080.2).
pub mod ingestion_rung;

/// The ontology slice one extraction unit needs (MEDULLA-INGEST-WORKER-R913).
#[cfg(all(feature = "blob", feature = "decide"))]
pub mod ontology_slice;

/// The served explanation of one fact (MEDULLA-INGEST-WORKER-R921.7).
#[cfg(all(feature = "redb", feature = "blob"))]
pub mod fact_explanation;

/// The commit-time entailment maintainer of ontology-admitted batches
/// (MEDULLA-INGEST-WORKER-R921.6).
#[cfg(all(feature = "redb", feature = "blob"))]
pub mod entailment_maintainer;

/// Competency checks of a proposed ontology (MEDULLA-INGEST-WORKER-R002.13).
#[cfg(feature = "blob")]
pub mod competency_check;

/// The stratified document sample of ontology induction (MEDULLA-INGEST-WORKER-R002.11).
pub mod ontology_sample;

/// Moved from the facade (MEDULLA-CONTRACT-R056).
#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
pub mod repository_enrichment_worker;

// What both enrichment consumers do with work that did not run
#[cfg(feature = "redb")]
pub mod repository_enrichment_retry;

/// Moved from the facade (MEDULLA-CONTRACT-R056).
#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
pub mod repository_index;

/// Lowering of the served `SemanticEnrich` writes (MEDULLA-DECISION-ENGINE-R614.3).
#[allow(missing_docs)]
pub mod semantic_enrichment;

pub mod source_bisect;

// MEDULLA-SCM-R008 — gate verdicts are sealed records.
/// Defect intake: a symptom lands on the defect of its signature (MEDULLA-SDLC-R003.3).
pub mod defect_intake;
pub mod gate_verdict;

// The ambient auth posture these tests run under (MEDULLA-CONTRACT-R056.18).
#[cfg(test)]
use medulla_test_ambient_auth as _;
