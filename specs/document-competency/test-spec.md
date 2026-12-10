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

## Negative and boundary cases

- R005 asserts that refused statements answer no SPARQL query.
- R009 asserts that the tenant graph holds no staging fact.
- R010 asserts that 20 corrupt documents fail alone and the drain completes.
