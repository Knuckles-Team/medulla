# MEDULLA-CQ-DOC — Research

The capability comparison that motivates these questions is in [`../ingest-worker/research.md`](../ingest-worker/research.md), section "Document intelligence comparison". This file holds the readiness ledger of the question spec.

## Grounding

- Entry point: `crates/medulla-server-graph/src/dispatch/graph_pipeline/native_routes.rs:692` routes `SourceIngest`.
- Entry point: `crates/medulla-handler-ingest/src/source_ingestion.rs:70` (`prepare`) normalizes document records.
- Caller: `crates/medulla-handler-ingest/src/source_ingestion/documents.rs:276` (`normalize_record`) chunks and decomposes document text.
- Data store: `crates/medulla-handler-ingest-source/src/source_ingestion/facts.rs:725` (`admit_facts`) writes admitted facts.
- Existing row: `MEDULLA-TYPED-PACKS-R103` imports the fixture ontology.
- Existing row: `MEDULLA-INGEST-WORKER-R920`, `MEDULLA-INGEST-WORKER-R921`, `MEDULLA-INGEST-WORKER-R922`, `MEDULLA-INGEST-WORKER-R002`, `MEDULLA-INGEST-WORKER-R605` are the capabilities under test.
- Existing row: `MEDULLA-UNIFIED-DATA-PLANE-R030` and `MEDULLA-FEDERATED-QUERY-R653` are the identity and retrieval capabilities under test.
- Contract: `contracts/scion-recorded-batches.md:1`.
- Cross-repo row: `SCION-SOURCE-INGEST-R921.6` records the worker batches; `SCION-CONNECTOR-CONTROL-R936.7` records the codec output.
- Existing code for `MEDULLA-CQ-DOC-R012`: `Discover` and `SemanticSearch` in `crates/medulla-handler-graph-operations/src/graph_ops/semantic.rs` are the served arms; `rrf_fuse` in `crates/medulla-text/src/lib.rs` is the rank fusion the engine already carries.

## Assumptions

- A-1: the recorded worker batches stand in for a language model. Status: decided D-1. Decision: the engine calls no model; its proof replays the SDK worker's recorded batches.
- A-2: the novel is in the public domain. Status: resolved-by-fact `tests/retrieval/test_corpus_retrieve_served.py:391`. Decision: the engine tests already commit a sentence of this novel. The author died in 1817. Decision: commit chapters 1 to 12 as plain text.
- A-3: the full stack through the door is proved outside this repository. Status: decided D-2. Decision: the arbora operation rows run the same corpus through the door; this spec proves the engine wire.
- A-4: the scale corpus is generated, not committed. Status: decided D-3. Decision: `make_corpus.py` writes it from a fixed seed, so the repository holds no generated artifact.
- A-5: recorded embeddings stand in for an embedding endpoint. Status: decided D-4. Decision: the engine holds no model, so the case replays vectors keyed by the digest of the embedded text, and a missing vector fails the case by name.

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
- retrieval-quality: MEDULLA-CQ-DOC-R012 (graded questions, three arms, one receipt)

## Contradictions

- same-repo: none found; the capability rows each own one capability and this spec only cites them
- cross-repo-index: none found; every cited row of the ingest, unified data plane, retrieval, typed-packs, connector and arbora specs exists in the index
- constitution: none found; no model runs inside the engine
- ecosystem-boundaries: none found; extraction stays in the SDK, admission and reasoning stay in the engine

## Decisions

- D-1: The recorded worker batches stand in for a language model, so the engine calls no model.
- D-2: The arbora door rows prove the full stack, and this spec proves the engine wire.
- D-3: The scale corpus is generated from a fixed seed and never committed.
- D-4: Relevance is judged on source spans and the embedding vectors are recorded, so the measurement survives a change of chunking strategy.

## Alternatives

- A hand-written answer graph per question. Rejected: it proves the query, not the ingestion path.
- One test file per capability spec. Rejected: one corpus and one table keep every question on the same ingested state.
- A live model call in the engine test. Rejected: non-deterministic, and the engine owns no model call.
- Judge relevance by chunk id. Rejected: a change of chunking strategy would invalidate every judgment.
- Report only the hybrid arm. Rejected: the claim that hybrid retrieval beats a single arm needs both single arms in the same receipt.

## Review

- Author: the spec-doc-intel authoring lane
- Reviewer: spec-readiness reviewer agent DOC-R
- R-1: A-2 was resolved-by-fact with no citation. Closed by: MEDULLA-CQ-DOC-R001.1
- R-2: R001.3 named itself as its own missing-dependency cover, so the matrix covered nothing. Closed by: MEDULLA-CQ-DOC-R001.3
- R-3: R004 and R006 admit batches yet said no partial failure; R005 covers refused statements leaving no graph data. Closed by: MEDULLA-CQ-DOC-R005
- R-4: The Authz cells said one tenant, which is not an authorization reason. Closed by: MEDULLA-CQ-DOC-R001.3
- R-5: Checked 7 of 13 leaf rows against code: the named rejection codes, admit and retrieval functions all exist. Closed by: MEDULLA-CQ-DOC-R005
- R-6: `Method::SourceDrainControl` has no code yet, and the owning row plans it. Closed by: MEDULLA-CQ-DOC-R010
- R-7: The Contradictions line named an internal tool. Closed by: MEDULLA-CQ-DOC-R001

## Competitive technique and targets (R012)

Specialist retrieval systems publish a quality number for a labelled question set, with one score for ranked passages that answer the question and one for the share of answering passages found in the first results. Their usual finding is that the dense arm alone misses exact names and the keyword arm alone misses paraphrase, and that a blend of both beats either. They also report that a chunk that names its subject only by a pronoun is missed unless a short document-level line is embedded with it.

The row copies the method, not a number: 200 questions graded 1 to 3 on source spans, three served arms, and one receipt. Target derivation. Recall at 10 of 0.90 means that nine of ten answering spans are found in the first ten results; with 140 direct questions at about 0.95 and 60 context-dependent questions at no less than 0.80 the weighted figure is 0.90. The nDCG floor of 0.75 allows an answering passage at rank 3 on average (a gain of about 0.5 at rank 3 against 1.0 at rank 1, averaged with the many first-rank hits). The 3-point hybrid margin is the smallest gap that 200 questions can show: one question moves recall by 0.5 points, so a 3-point gap is six questions. Citation precision of 0.95 allows for the 5 percent of table passages whose cell range joins cells with a different separator than the corpus text.
