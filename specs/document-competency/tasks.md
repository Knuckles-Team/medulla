# MEDULLA-CQ-DOC — Implementation tasks

Governing spec: [spec.md](spec.md). Design: [plan.md](plan.md).

Producer first: the corpus and recorded batches, then the harness, then one case per question.

- [ ] T001 [P] [US1] MEDULLA-CQ-DOC-R001.1 Fixture: the document corpus.
- [ ] T002 [P] [US1] MEDULLA-CQ-DOC-R001.2 Fixture: the kinship ontology and the recorded worker batches.
- [ ] T003 [US1] MEDULLA-CQ-DOC-R001.3 Harness: one served engine, one tenant, one table of questions.
- [ ] T004 [US1] MEDULLA-CQ-DOC-R001 The document competency corpus and its served harness (rollup).
- [ ] T005 [US2] MEDULLA-CQ-DOC-R002 Q1: table passages hold whole rows and re-extract.
- [ ] T006 [US2] MEDULLA-CQ-DOC-R003 Q2: derived text names its model.
- [ ] T007 [US1] MEDULLA-CQ-DOC-R004 Q3: sisters cite their passages.
- [ ] T008 [US1] MEDULLA-CQ-DOC-R005 Q4: refused statements are typed and absent.
- [ ] T009 [US1] MEDULLA-CQ-DOC-R006 Q5: children are entailed and explained.
- [ ] T010 [US1] MEDULLA-CQ-DOC-R007 Q6: the Darcy link is explained and reverts.
- [ ] T011 [US1] MEDULLA-CQ-DOC-R008 Q7: an entity question returns passages.
- [ ] T012 [US3] MEDULLA-CQ-DOC-R009 Q8: the model proves it answers after revision.
- [ ] T013 [US4] MEDULLA-CQ-DOC-R010 Q9: the scale corpus imports with named failures.
- [ ] T014 [US4] MEDULLA-CQ-DOC-R011 Q10: the portable model re-imports equal.
- [ ] T015 [US5] MEDULLA-CQ-DOC-R012 Q11: graded retrieval quality with citations.
  - Files: new: `tests/doc_competency`, new: `tests/doc_competency/test_competency_served.py`, new: `tests/fixtures/doc_competency`, new: `tests/fixtures/doc_competency/retrieval`, new: `tests/fixtures/doc_competency/retrieval/make_retrieval.py`, new: `tests/fixtures/doc_competency/retrieval/spec.json`, new: `tests/fixtures/doc_competency/retrieval/questions.jsonl`, new: `tests/fixtures/doc_competency/recorded`, new: `tests/fixtures/doc_competency/recorded/embeddings.json`, `tests/retrieval`, `docs/benchmarks.md`.
  - Types: n/a: a test row adds no engine type; the question record is the JSON line `{id: str, text: str, keywords: list[str], kind: "direct" or "context_dependent", judgments: list[{document_id: str, start: int, end: int, grade: int}]}` with `grade` in 1 to 3 and `start` less than `end` in characters of the document text; `spec.json` is `{embedding_model: str, dimensions: int, seed: int}`.
  - Wire: n/a: the test calls existing served methods only. Wire change: no.
  - Refusal triggers: none.
  - Machine: n/a: a question case holds no lifecycle.
  - Storage: n/a: fixtures are committed files, `questions.jsonl` and `embeddings.json` are written by `make_retrieval.py` from the committed corpus and seed 20261218, and no generated artifact is committed beyond the recorded embeddings keyed by the SHA-256 of the embedded text. Migration: none.
  - Flags: n/a: no cargo feature and no knob; the case runs with the knob defaults of the capability rows and the stub embedder endpoint replays `embeddings.json`.
  - Semantics: concurrency: the case runs after the shared ingest of the harness and sends its queries one at a time; idempotency: the same engine state and the same questions give the same ranked lists, so a rerun gives the same receipt; durability: the case writes nothing to the engine, and the receipt file is written once after all three arms finish.
  - Limits: 200 questions, 10 results per question, 3 arms, so 600 served calls per run; the targets are recall at 10 of at least 0.90, nDCG at 10 of at least 0.75, citation precision of at least 0.95 and a hybrid margin of at least 3 points over the best single arm; the numbers are starting defaults and a measurement on this platform replaces them.
  - Observability: the receipt `retrieval_quality` holds, for each arm `vector`, `lexical` and `hybrid`, the keys `recall_at_10`, `ndcg_at_10` and `citation_precision`, plus `questions` (200), `context_dependent` (60), `host_class` and `fixture`; the case prints the same keys as one JSON line per arm.
  - Security: the case runs as one tenant principal with `graph:read` and `graph:write` on its own disposable engine; the corpus is public-domain text and generated documents, and no other tenant's data is read.
  - Out of scope: how chunks are cut and prefixed (MEDULLA-INGEST-WORKER-R924), how a citation is verified (MEDULLA-INGEST-WORKER-R925), embedding throughput (MEDULLA-FEDERATED-QUERY-R953), and answer generation, which no medulla row measures.
  - Docs: `docs/benchmarks.md` (a row for the receipt `retrieval_quality` with its three targets).
  - Accept: `pytest tests/doc_competency/test_competency_served.py -k test_q11_retrieval_quality_meets_targets`.
