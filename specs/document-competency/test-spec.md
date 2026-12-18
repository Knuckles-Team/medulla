# MEDULLA-CQ-DOC — Test specification

Governing spec: [spec.md](spec.md). Every row is proved by one case of the served table test, which drives a disposable engine through `medulla/client.py` and asserts served responses only.

## Row proofs

| Row | Proof | Level |
|---|---|---|
| `MEDULLA-CQ-DOC-R001` | `tests/doc_competency/test_competency_served.py::test_every_question_is_answered` (planned) | L4 |
| `MEDULLA-CQ-DOC-R001.1` | `tests/doc_competency/test_competency_served.py::test_corpus_digests_match` (planned) | L4 |
| `MEDULLA-CQ-DOC-R001.2` | `tests/doc_competency/test_competency_served.py::test_recorded_batches_decode` (planned) | L4 |
| `MEDULLA-CQ-DOC-R001.3` | `tests/doc_competency/test_competency_served.py::test_every_question_is_answered` (planned) | L4 |
| `MEDULLA-CQ-DOC-R002` | `tests/doc_competency/test_competency_served.py::test_q1_table_passages_hold_whole_rows` (planned) | L4 |
| `MEDULLA-CQ-DOC-R003` | `tests/doc_competency/test_competency_served.py::test_q2_derived_text_names_its_model` (planned) | L4 |
| `MEDULLA-CQ-DOC-R004` | `tests/doc_competency/test_competency_served.py::test_q3_sisters_cite_passages` (planned) | L4 |
| `MEDULLA-CQ-DOC-R005` | `tests/doc_competency/test_competency_served.py::test_q4_refusals_are_typed_and_absent` (planned) | L4 |
| `MEDULLA-CQ-DOC-R006` | `tests/doc_competency/test_competency_served.py::test_q5_children_are_entailed_and_explained` (planned) | L4 |
| `MEDULLA-CQ-DOC-R007` | `tests/doc_competency/test_competency_served.py::test_q6_darcy_link_is_explained_and_reverts` (planned) | L4 |
| `MEDULLA-CQ-DOC-R008` | `tests/doc_competency/test_competency_served.py::test_q7_entity_question_returns_passages` (planned) | L4 |
| `MEDULLA-CQ-DOC-R009` | `tests/doc_competency/test_competency_served.py::test_q8_model_proves_it_answers_after_revision` (planned) | L4 |
| `MEDULLA-CQ-DOC-R010` | `tests/doc_competency/test_competency_served.py::test_q9_scale_corpus_imports_with_named_failures` (planned) | L4, nightly |
| `MEDULLA-CQ-DOC-R011` | `tests/doc_competency/test_competency_served.py::test_q10_portable_model_reimports_equal` (planned) | L4 |
| `MEDULLA-CQ-DOC-R012` | `tests/doc_competency/test_competency_served.py::test_q11_retrieval_quality_meets_targets` (planned) | L4 |

## Failure modes

| Row | Invalid input | Missing dependency | Concurrency or race | Partial failure | Retry and idempotency | Timeout or limit | Authz boundary | Upgrade, migration, rollback |
|---|---|---|---|---|---|---|---|---|
| `MEDULLA-CQ-DOC-R001.1` | n/a: fixture data, no runtime input | n/a: no prerequisite | n/a: one sequential case | n/a: the case asserts one served answer | n/a: the harness starts a fresh engine | n/a: bounded fixture | n/a: the case runs as one tenant principal and the capability rows own the checks | n/a: no stored format change |
| `MEDULLA-CQ-DOC-R001.2` | n/a: fixture data, no runtime input | MEDULLA-CQ-DOC-R001.3 | n/a: one sequential case | n/a: the case asserts one served answer | n/a: the harness starts a fresh engine | n/a: bounded fixture | n/a: the case runs as one tenant principal and the capability rows own the checks | n/a: no stored format change |
| `MEDULLA-CQ-DOC-R001.3` | n/a: fixture data, no runtime input | MEDULLA-CQ-DOC-R001.1 | n/a: one sequential case | n/a: the case asserts one served answer | n/a: the harness starts a fresh engine | n/a: bounded fixture | n/a: the case runs as one tenant principal and the capability rows own the checks | n/a: no stored format change |
| `MEDULLA-CQ-DOC-R002` | n/a: fixture data, no runtime input | MEDULLA-CQ-DOC-R001.3 | n/a: one sequential case | n/a: the case asserts one served answer | n/a: the harness starts a fresh engine | n/a: bounded fixture | n/a: the case runs as one tenant principal and the capability rows own the checks | n/a: no stored format change |
| `MEDULLA-CQ-DOC-R003` | n/a: fixture data, no runtime input | MEDULLA-CQ-DOC-R001.3 | n/a: one sequential case | n/a: a derived batch replay is atomic and the ingest worker owns it | n/a: the harness starts a fresh engine | n/a: bounded fixture | n/a: the case runs as one tenant principal and the capability rows own the checks | n/a: no stored format change |
| `MEDULLA-CQ-DOC-R004` | n/a: fixture data, no runtime input | MEDULLA-CQ-DOC-R001.3 | n/a: one sequential case | MEDULLA-CQ-DOC-R005 | n/a: the harness starts a fresh engine | n/a: bounded fixture | n/a: the case runs as one tenant principal and the capability rows own the checks | n/a: no stored format change |
| `MEDULLA-CQ-DOC-R005` | MEDULLA-CQ-DOC-R005 | MEDULLA-CQ-DOC-R001.2 | n/a: one sequential case | MEDULLA-CQ-DOC-R005 | MEDULLA-CQ-DOC-R004 | n/a: bounded fixture | n/a: the case runs as one tenant principal and the capability rows own the checks | n/a: no stored format change |
| `MEDULLA-CQ-DOC-R006` | n/a: fixture data, no runtime input | MEDULLA-CQ-DOC-R001.3 | n/a: one sequential case | MEDULLA-CQ-DOC-R005 | n/a: the harness starts a fresh engine | n/a: bounded fixture | n/a: the case runs as one tenant principal and the capability rows own the checks | n/a: no stored format change |
| `MEDULLA-CQ-DOC-R007` | n/a: recorded batches | MEDULLA-CQ-DOC-R001.2 | n/a: one sequential case | MEDULLA-CQ-DOC-R007 | MEDULLA-CQ-DOC-R007 | n/a: bounded fixture | n/a: the case runs as one tenant principal and the capability rows own the checks | MEDULLA-CQ-DOC-R007 |
| `MEDULLA-CQ-DOC-R008` | n/a: fixture data, no runtime input | MEDULLA-CQ-DOC-R001.3 | n/a: one sequential case | n/a: the case asserts one served answer | n/a: the harness starts a fresh engine | n/a: bounded fixture | n/a: the case runs as one tenant principal and the capability rows own the checks | n/a: no stored format change |
| `MEDULLA-CQ-DOC-R009` | MEDULLA-CQ-DOC-R009 | MEDULLA-CQ-DOC-R001.2 | n/a: one sequential case | MEDULLA-CQ-DOC-R009 | MEDULLA-CQ-DOC-R009 | n/a: bounded fixture | MEDULLA-CQ-DOC-R009 | n/a: no stored format change |
| `MEDULLA-CQ-DOC-R010` | MEDULLA-CQ-DOC-R010 | MEDULLA-CQ-DOC-R001.1 | MEDULLA-CQ-DOC-R010 | MEDULLA-CQ-DOC-R010 | MEDULLA-CQ-DOC-R010 | MEDULLA-CQ-DOC-R010 | n/a: the case runs as one tenant principal and the capability rows own the checks | MEDULLA-CQ-DOC-R010 |
| `MEDULLA-CQ-DOC-R011` | n/a: fixture data, no runtime input | MEDULLA-CQ-DOC-R001.3 | n/a: one sequential case | n/a: the import is one atomic ontology import the typed-packs spec owns | n/a: the harness starts a fresh engine | n/a: bounded fixture | n/a: the case runs as one tenant principal and the capability rows own the checks | n/a: no stored format change |
| `MEDULLA-CQ-DOC-R012` | MEDULLA-CQ-DOC-R012 (a judged span missing from the corpus fails the fixture check by question id). | MEDULLA-CQ-DOC-R001.3 (the harness provides the ingested corpus; a missing recorded embedding fails the case by text digest). | n/a: the case sends its queries one at a time after the shared ingest. | n/a: the case asserts one served answer per arm and writes nothing to the engine. | n/a: the same engine state and questions give the same receipt. | n/a: bounded fixture of 200 questions and 600 served calls. | n/a: the case runs as one tenant principal and the capability rows own the checks. | n/a: no stored format change. |

## Negative and boundary cases

- R005 asserts that refused statements answer no SPARQL query.
- R009 asserts that the tenant graph holds no staging fact.
- R010 asserts that 20 corrupt documents fail alone and the drain completes.

## Row test entries

- `MEDULLA-CQ-DOC-R012`: new: `tests/doc_competency/test_competency_served.py::test_q11_retrieval_quality_meets_targets` (L4, planned) proves the Outcome.
  - Tests: new: `tests/doc_competency/test_competency_served.py::test_q11_retrieval_quality_meets_targets`, new: `tests/doc_competency/test_competency_served.py::test_q11_the_two_single_arms_are_reported`.
  - Fixture: `retrieval_200`: the corpus of R001.1 ingested through R924 with the recorded `context_summary` lines, plus new: `tests/fixtures/doc_competency/retrieval/questions.jsonl` (200 questions, 140 direct and 60 context-dependent, judged spans in 3 grades) and new: `tests/fixtures/doc_competency/recorded/embeddings.json` from the pinned model declared in new: `tests/fixtures/doc_competency/retrieval/spec.json`.
  - Asserts: for the `hybrid` arm recall at 10 >= 0.90, nDCG at 10 >= 0.75 (gain 2^grade - 1, discount log2(rank + 1)) and citation precision >= 0.95 (the cited text equals the committed corpus text at the returned evidence range); hybrid recall at 10 minus the larger of the `vector` and `lexical` recall at 10 is >= 0.03; the receipt holds all three arms and all three keys for each; the 60 context-dependent questions have hybrid recall at 10 >= 0.80.
  - Negative: a question whose judged span is missing from the corpus fails the fixture check with the question id; an arm that is absent from the receipt fails the case; a `lexical` arm run with a non-empty `query_embedding` fails the case (the arms must differ); a returned citation whose text differs from the corpus at its range counts against citation precision.
