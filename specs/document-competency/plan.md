# MEDULLA-CQ-DOC — Implementation plan

Governing spec: [spec.md](spec.md). Rows: [requirements.md](requirements.md).

## Summary

Document ingestion is complete when ten plain questions about a public-domain novel and two office documents answer through served engine methods. Each answer comes from engine-produced facts and cites its passage. The questions cover structure-aware splitting, derived text, ontology-validated admission, refusals, entailment, identity, entity retrieval with passages, model proof, managed import at scale and the portable model format. The capability rows live in their owning specs; this spec holds the questions, the corpus and one table-driven served test.

## Technical Context

- **Language/Version**: Python 3.14 (floor 3.12) for the served test; Rust 2021 edition on the pinned toolchain for the engine under test.
- **Primary Dependencies**: `medulla/client.py`; the corpus script uses the Python standard library only (`zipfile` for the EPUB and DOCX files).
- **Storage**: the disposable engine of the served harness; fixtures under `tests/fixtures/doc_competency/`.
- **Testing**: `tests/doc_competency/test_competency_served.py` (planned), one case per question; R010 is marked `slow` and runs nightly.
- **Target Platform**: Linux x86_64 and aarch64 hosts.
- **Project Type**: served acceptance tests and fixtures.
- **Performance Goals**: the scale question holds the budget of MEDULLA-INGEST-WORKER-R605.10.
- **Constraints**: no language model runs in this repository; the recorded batches replay the SDK worker; no hand-written answer graph.
- **Scale/Scope**: 15 rows over 5 user stories and 7 `FR-` labels.

## Constitution Check

- **R-I. The engine is native Rust and the only fact store**: pass. The questions read only engine facts.
- **R-II. Every wait has a deadline**: pass. The harness polls drain status with a 600 s deadline.
- **R-III. Every row sets budgets and names a benchmark**: pass. R010 names the drain budget of MEDULLA-INGEST-WORKER-R605.10.
- **R-IV. Crates are small, layered and cut over hard**: pass. No crate is added.
- **Organization standards**: pass. Each question is a row with a served test.

## Project Structure

```text
tests/doc_competency/test_competency_served.py      new (planned)
tests/doc_competency/conftest.py                     new (planned)
tests/doc_competency/corpus.py                       new (planned, digests)
tests/fixtures/doc_competency/make_corpus.py         new (planned)
tests/fixtures/doc_competency/corpus/                new (planned)
tests/fixtures/doc_competency/ontology/              new (planned)
tests/fixtures/doc_competency/recorded/              new (planned)
tests/fixtures/doc_competency/retrieval/             new (planned: questions.jsonl, spec.json, make_retrieval.py)
```

## Phase 0: Research

The unknowns and their resolution are in [research.md](research.md): the choice of corpus, how to prove extraction without a model in this repository, and where the full-stack proof lives.

## Phase 1: Design

- **Owner.** Medulla owns the questions and the engine answers. The SDK owns the worker and the codec; arbora owns the door.
- **Cohesion.** The corpus, the recorded batches and the question table change together; the capability rows change for their own reasons and stay in their specs.
- **Dependency direction.** The test depends on the client and the fixtures; no production code depends on this spec.
- **Interface depth.** None: one table of questions and one harness fixture.
- **Special cases.** None: every question is one case of the same table.
- **State.** No lifecycle is added; the drain state of R010 is the machine of MEDULLA-INGEST-WORKER-R605.7.
- **Environment.** Nothing a deployment varies.

### Retrieval quality (R012)

- Owner. Medulla; the capability rows R924 and R925 of the ingest-worker spec own chunking and citations, and this row only measures them.
- Cohesion. The 200 questions, their judged spans and the recorded embeddings change together and live under `tests/fixtures/doc_competency/retrieval/`.
- Dependency direction. The test depends on the client and the fixtures; no production code depends on this row.
- Interface depth. None: one case in the question table.
- Special cases. None: the three arms differ by the served method and its arguments only.
- State. None.
- Environment. The pinned embedding model name and the seed are declared in `spec.json`, never read from the environment.
- Choice made: relevance is judged on source spans, not on chunk ids. The other design, judging chunk ids, is rejected because every chunking strategy would need its own judgments.

## Phase 2: Task approach

Fixtures first (R001.1, R001.2), then the harness (R001.3), then one case per question in the order of the capability rows they depend on.

## Complexity Tracking

None.

## Build contract

- Each case asserts on served responses only and never reads engine internals.
- Each committed fixture has a recorded content digest in `tests/doc_competency/corpus.py`.
- The `slow` marker gates R010 to the nightly run.
- R012 publishes the receipt `retrieval_quality` (MEDULLA-DURABLE-KERNEL-R042.9); no claim is published for a run that did not happen.

## Production caller chain

- Q1, Q2: `Method::SourceIngest` → `route_source_ingestion_request` (`crates/medulla-server-graph/src/dispatch/graph_pipeline/native_routes.rs:692`) → `prepare` (`crates/medulla-handler-ingest/src/source_ingestion.rs:70`) → `normalize_record` or `admit_derived_fragments`.
- Q3 to Q7: `Method::SourceIngest` → `admit_facts` (`crates/medulla-handler-ingest-source/src/source_ingestion/facts.rs:725`) → `admit_against_ontology`; reads through `Method::Sparql`, `Method::ExplainFact` and `Method::CorpusRetrieve`.
- Q8: `Method::OntologySample`, `Method::ProposalRevise` and `Method::CompetencyCheck` through the `route_web_ingest` arms.
- Q9: `Method::StartSourceDrain`, `Method::SourceDrainControl` and `Method::SourceDrainStatus` through `dispatch_source_ingest_methods`.
- Q10: `Method::GraphSchema` `ImportOntology` and `GraphSchemaGet`.
- Q11: `Method::SemanticSearch` and `Method::Discover` (`crates/medulla-handler-graph-operations/src/graph_ops/semantic.rs`) after `SourceIngest` has chunked and embedded the corpus; citations from `verify_citation` (MEDULLA-INGEST-WORKER-R925).

## Cross-repo seams

- Recorded worker batches and the portable form: `SCION-SOURCE-INGEST-R921.6`, `SCION-CONNECTOR-CONTROL-R936.1` and `SCION-CONNECTOR-CONTROL-R936.7` provide, `MEDULLA-CQ-DOC-R001.2`, `MEDULLA-CQ-DOC-R004` and `MEDULLA-CQ-DOC-R011` consume. Contract: [scion-recorded-batches.md](contracts/scion-recorded-batches.md).
