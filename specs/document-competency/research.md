# MEDULLA-CQ-DOC — Research

The capability comparison that motivates these questions is in [`../ingest-worker/research.md`](../ingest-worker/research.md), section "Document intelligence comparison". This file holds the readiness ledger of the question spec.

## Grounding

- Entry point: `crates/medulla-server-graph/src/dispatch/graph_pipeline/native_routes.rs:692` routes `SourceIngest`.
- Entry point: `crates/medulla-h-ingest-transcript/src/source_ingestion.rs:367` (`prepare`) normalizes document records.
- Caller: `crates/medulla-h-ingest/src/source_ingestion/documents.rs:276` (`normalize_record`) chunks and decomposes document text.
- Data store: `crates/medulla-h-ingest-repository/src/source_ingestion/facts.rs:725` (`admit_facts`) writes admitted facts.
- Existing row: `MEDULLA-TYPED-PACKS-R103` imports the fixture ontology.
- Existing row: `MEDULLA-INGEST-WORKER-R920`, `MEDULLA-INGEST-WORKER-R921`, `MEDULLA-INGEST-WORKER-R922`, `MEDULLA-INGEST-WORKER-R002`, `MEDULLA-INGEST-WORKER-R605` are the capabilities under test.
- Existing row: `MEDULLA-UNIFIED-DATA-PLANE-R030` and `MEDULLA-FEDERATED-QUERY-R653` are the identity and retrieval capabilities under test.
- Contract: `contracts/scion-recorded-batches.md:1`.
- Cross-repo row: `SCION-SOURCE-INGEST-R921.6` records the worker batches; `SCION-CONNECTOR-CONTROL-R936.7` records the codec output.

## Assumptions

- A-1: the recorded worker batches stand in for a language model. Status: decided D-1. Decision: the engine calls no model; its proof replays the SDK worker's recorded batches.
- A-2: the novel is in the public domain. Status: resolved-by-fact: first published 1813; the author died in 1817. Decision: commit chapters 1 to 12 as plain text.
- A-3: the full stack through the door is proved outside this repository. Status: decided D-2. Decision: the arbora operation rows run the same corpus through the door; this spec proves the engine wire.
- A-4: the scale corpus is generated, not committed. Status: decided D-3. Decision: `make_corpus.py` writes it from a fixed seed, so the repository holds no generated artifact.

## Gap sweep

- crud: MEDULLA-CQ-DOC-R004
- consumers: MEDULLA-CQ-DOC-R001.3
- config: n/a: the questions add no knob; they run with the knob defaults of the capability rows
- docs: MEDULLA-CQ-DOC-R001
- observability: MEDULLA-CQ-DOC-R010
- security-privacy: MEDULLA-CQ-DOC-R005
- performance: MEDULLA-CQ-DOC-R010
- deploy: n/a: test fixtures only
- non-goals: n/a: live model calls are out of scope per A-1

## Contradictions

- same-repo: none found; the capability rows each own one capability and this spec only cites them
- cross-repo-index: none found with `pipelines-hook spec-id-index`
- constitution: none found; no model runs inside the engine
- ecosystem-boundaries: none found; extraction stays in the SDK, admission and reasoning stay in the engine

## Alternatives

- A hand-written answer graph per question. Rejected: it proves the query, not the ingestion path.
- One test file per capability spec. Rejected: one corpus and one table keep every question on the same ingested state.
- A live model call in the engine test. Rejected: non-deterministic, and the engine owns no model call.

## Review

- Author: the spec-doc-intel authoring lane
- Reviewer: pending
