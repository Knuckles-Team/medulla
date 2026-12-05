# Seam: document intelligence operations through the arbora door

Provider: medulla MEDULLA-INGEST-WORKER-R002.14
Provider: medulla MEDULLA-INGEST-WORKER-R921.7
Provider: medulla MEDULLA-INGEST-WORKER-R605.9
Provider: medulla MEDULLA-UNIFIED-DATA-PLANE-R030.8
Consumer: arbora ARBORA-OPS-R988.2
Consumer: arbora ARBORA-OPS-R988.3
Consumer: arbora ARBORA-OPS-R988.4

## Wire shape

Arbora serves each engine method as a generated `eg.*` operation: `OntologySample`, `ProposalRevise` and `CompetencyCheck` (R002.14); `ExplainFact` (R921.7); `SourceDrainControl` beside `StartSourceDrain` and `SourceDrainStatus` (R605.9); `RevokeEntityLink` (R030.8). The request and response bodies are the engine types named by those rows, unchanged. The `why` intent resolves a fact question to `ExplainFact`.

## Refusal codes

`SAMPLE_SCOPE_EMPTY`, `SAMPLE_UNKNOWN`, `PROPOSAL_UNKNOWN`, `PROPOSAL_EDIT_INVALID`, `CQ_QUERY_INVALID`, `FACT_NOT_FOUND`, `DRAIN_UNKNOWN`, `TRANSITION_REFUSED`, `LINK_NOT_FOUND` and `INVALID_ARGUMENT`. Arbora passes each code through unchanged.

## Authoritative types

`OntologySampleRequest`, `ProposalRevision`, `CompetencyCheckRequest` and `CqVerdict` in `crates/medulla-ingestion-types/src/`; `ExplainFactRequest` and `FactExplanation` in `crates/medulla-protocol-types/src/protocol/method/method_11.rs` and `fact_explanation.rs`; `DrainControl` in `method_11.rs`.

## Test vectors

`tests/ingest/test_ontology_modelling_served.py::test_question_answered_only_after_revision` and `tests/ingest/test_ontology_admission_served.py::test_only_valid_facts_enter_and_entailments_explain` in medulla; the arbora operation tests of ARBORA-OPS-R988.6.
