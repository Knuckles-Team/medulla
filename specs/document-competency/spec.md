# MEDULLA-CQ-DOC — Document competency questions

Owner: medulla. Cross-repo IDs: SCION-SOURCE-INGEST-R921.6 (recorded worker batches), SCION-CONNECTOR-CONTROL-R936.7 (portable ontology codec), ARBORA-OPS-R988.6 (the same questions through the arbora door).

## Delivery mapping

Component: competency questions for document ingestion into the knowledge graph.
Part: eg.packs.cq.doc — Document questions

Depends-on: `MEDULLA-INGEST-WORKER-R920` (structure-aware splitting), `MEDULLA-INGEST-WORKER-R921` (ontology-validated admission), `MEDULLA-INGEST-WORKER-R922` (derived text), `MEDULLA-INGEST-WORKER-R002` (ontology modelling), `MEDULLA-INGEST-WORKER-R605` (managed drains), `MEDULLA-UNIFIED-DATA-PLANE-R030` (entity resolution), `MEDULLA-FEDERATED-QUERY-R653` (entity retrieval with passages).

## Outcome

An operator loads a book and a few office documents and asks plain questions of the result. Each question is answered by a served engine method from engine-produced facts, and each answer cites the passage that states it. A question passes only when the served path answers it; a hand-written fixture graph proves nothing.

## User Scenarios & Testing

### User Story 1 - Ask a book who is related to whom, with the passage that says so (Priority: P1)

The user is an analyst who ingests a public-domain novel. The outcome is a graph whose facts follow one admitted ontology, whose implied facts are derived, and whose every fact cites its passage.

**Acceptance scenarios**

1. **Given** the novel and its recorded extraction batches, **When** the analyst asks for Elizabeth Bennet's sisters, **Then** four sisters answer and each cites a passage whose span re-extracts.
2. **Given** only `hasParent` facts for the daughters, **When** the analyst asks for Mr. Bennet's children, **Then** five children answer from entailment with a proof down to the passages.
3. **Given** statements the ontology does not allow, **When** the analyst lists refused statements, **Then** each reads back with its reason and none is graph data.

Independent test: `tests/doc_competency/test_competency_served.py::test_q3_sisters_cite_passages`.

### User Story 2 - Keep document structure and images (Priority: P1)

The user ingests a document with a table, a list, a figure and a scanned letter. The outcome is passages that keep rows and items whole and derived text that names its model.

**Acceptance scenarios**

1. **Given** a 30-row table with a caption, **When** its passages are read, **Then** each holds whole rows, the header and the caption.
2. **Given** a scanned page and a figure, **When** the recorded derived batch arrives, **Then** their passages are marked derived and name the model.

Independent test: `tests/doc_competency/test_competency_served.py::test_q1_table_passages_hold_whole_rows`.

### User Story 3 - Prove a model before adopting it (Priority: P2)

The user drafts an ontology from a sample of the book. The outcome is a proof, by query, that the model answers the questions the user cares about.

**Acceptance scenarios**

1. **Given** a draft without a marriage property, **When** the user checks "who married whom?", **Then** the check answers `Unanswerable` and names the missing term.
2. **Given** a revision that adds the property, **When** the check runs again, **Then** it answers with evidence and the tenant graph holds no staging fact.

Independent test: `tests/doc_competency/test_competency_served.py::test_q8_model_proves_it_answers_after_revision`.

### User Story 4 - Import thousands of documents and move models between tools (Priority: P2)

The user imports a large corpus as one job and exchanges models in a portable format. The outcome is a job that survives restarts and names its failures, and a model that round-trips without loss.

**Acceptance scenarios**

1. **Given** 2,000 documents with 20 corrupt ones, **When** the job pauses, the engine restarts and the job resumes, **Then** 1,980 documents import once and 20 are listed with their code.
2. **Given** the kinship model in the portable format, **When** it is imported, **Then** its classes, properties and cardinalities equal the Turtle source.

Independent test: `tests/doc_competency/test_competency_served.py::test_q9_scale_corpus_imports_with_named_failures`.

### Edge Cases

- A mention in two forms joins one node only through an explained, revocable `owl:sameAs` link.
- A revoked link never forms again from a resent batch.
- A staging fact never reaches the tenant graph.
- A corrupt document in a drain fails alone and never fails the drain.
- A derived passage never counts as source text.

### User Story 5 - Ask many questions and get the right cited passages (Priority: P2)

The user is an analyst who asks many questions of the same corpus. The outcome is a ranked list in which the passages that answer each question come first and each one cites the source span it was cut from.

**Acceptance scenarios**

1. **Given** 200 graded questions over the corpus, **When** each is sent to the served hybrid retrieval, **Then** at least 90 percent of the answering passages are in the top 10.
2. **Given** a passage that names its subject only by a pronoun, **When** the question names the subject, **Then** the contextual prefix lets the passage rank in the top 10.
3. **Given** each returned passage, **When** its citation is resolved, **Then** the cited text equals the source text at that span.

Independent test: `tests/doc_competency/test_competency_served.py::test_q11_retrieval_quality_meets_targets`.

## Requirements

- **FR-001**: one fixture corpus and one served harness run every question. Rows: `MEDULLA-CQ-DOC-R001.1`, `MEDULLA-CQ-DOC-R001.2`, `MEDULLA-CQ-DOC-R001.3`.
- **FR-002**: document structure and derived text answer from passages. Rows: `MEDULLA-CQ-DOC-R002`, `MEDULLA-CQ-DOC-R003`.
- **FR-003**: facts, refusals, entailments and identity answer with explanations. Rows: `MEDULLA-CQ-DOC-R004`, `MEDULLA-CQ-DOC-R005`, `MEDULLA-CQ-DOC-R006`, `MEDULLA-CQ-DOC-R007`.
- **FR-004**: one retrieval joins entities and passages. Rows: `MEDULLA-CQ-DOC-R008`.
- **FR-005**: models are proven by competency checks and move through the portable format. Rows: `MEDULLA-CQ-DOC-R009`, `MEDULLA-CQ-DOC-R011`.
- **FR-006**: a managed job imports a large corpus and names its failures. Rows: `MEDULLA-CQ-DOC-R010`.
- **FR-007**: graded retrieval quality over the corpus is measured through the served path and published as a receipt. Rows: `MEDULLA-CQ-DOC-R012`.

## Success Criteria

- **SC-001**: every question of the table passes on the served engine. Rows: `MEDULLA-CQ-DOC-R001.3`.
- **SC-002**: every answer row cites a passage whose span re-extracts. Rows: `MEDULLA-CQ-DOC-R004`, `MEDULLA-CQ-DOC-R008`.
- **SC-003**: no refused statement and no staging fact answers a tenant query. Rows: `MEDULLA-CQ-DOC-R005`, `MEDULLA-CQ-DOC-R009`.
- **SC-004**: the scale corpus imports at least 40 documents per second, model time excluded. Rows: `MEDULLA-CQ-DOC-R010`.
- **SC-005**: the hybrid arm reaches recall at 10 of at least 0.90, nDCG at 10 of at least 0.75 and citation precision of at least 0.95, and beats the best single arm by at least 3 points. Rows: `MEDULLA-CQ-DOC-R012`.

## Assumptions

- A-1: the recorded worker batches stand in for a language model in this spec. Status: decided D-1. Decision: the engine calls no model, so its competency proof replays the SDK worker's recorded output; the live worker is proved in SCION-SOURCE-INGEST-R921.6.
- A-2: *Pride and Prejudice* (1813) is in the public domain. Status: resolved-by-fact `tests/retrieval/test_corpus_retrieve_served.py:391`. Decision: the engine tests already commit a sentence of this novel. The author died in 1817.
- A-3: the full stack through arbora is proved outside this repository. Status: decided D-2. Decision: ARBORA-OPS-R988.6 runs the same corpus through the arbora door; this spec proves the engine wire.

## Why a new spec

`git grep -n "MEDULLA-CQ-" -- specs` finds three competency specs: connector questions (`MEDULLA-CQ-CONN`), the cross-source supply-chain question (`MEDULLA-CQ-XSRC`) and orchestration questions (`MEDULLA-CQ-ORCH`). None owns questions about documents ingested into the graph. The capability rows stay in their owning specs; this spec holds only the questions and their fixture corpus.
