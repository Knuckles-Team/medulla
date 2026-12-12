# MEDULLA-ANN-INDEX-QUALITY test-spec

Governing spec: [spec.md](spec.md).

## Tests

| Row | Test | Level | Proves |
|---|---|---|---|
| `MEDULLA-ANN-INDEX-QUALITY-R002` | `crates/medulla-ann/src/hnsw/search.rs::tests::pooled_visited_marks_are_generation_scoped` (planned) | L1 | N concurrent queries on one pool keep independent marks, and results match the unpooled path. |
| `MEDULLA-ANN-INDEX-QUALITY-R002` | `crates/medulla-graph-core/src/graph/core_expand.rs::tests::pooled_scratch_preserves_expand_results` (planned) | L1 | `expand_hops` returns the same hits in the same order with pooled scratch. |
| `MEDULLA-ANN-INDEX-QUALITY-R003` | `crates/medulla-semantic-index-service/src/lib.rs::tests::corrupt_generation_triggers_bounded_audited_rebuild` (planned) | L2 | A corrupt generation refuses `SEMANTIC_INDEX_CORRUPT`, the rebuild re-derives it and emits the audit event, and a failed rebuild keeps the refusal. |

## Failure modes

| Row | Invalid input | Missing dependency | Concurrency or race | Partial failure | Retry and idempotency | Timeout or limit | Authz boundary | Upgrade, migration, rollback |
|---|---|---|---|---|---|---|---|---|
| `MEDULLA-ANN-INDEX-QUALITY-R002` | n/a: the query inputs and their validation do not change | n/a: the pool is in-process scratch | MEDULLA-ANN-INDEX-QUALITY-R002 | n/a: a query either completes or returns its existing error | n/a: a read has no side effect | n/a: the existing query limits apply unchanged | n/a: prefilters run unchanged before the beam | n/a: no stored format changes |
| `MEDULLA-ANN-INDEX-QUALITY-R003` | MEDULLA-ANN-INDEX-QUALITY-R003 | n/a: authoritative shard state is always present when the service opens | n/a: the existing index-lifecycle fence orders rebuild and writes | MEDULLA-ANN-INDEX-QUALITY-R003 | n/a: a rebuild re-derives from authoritative state, so a repeat yields the same generation | n/a: the existing bounded reopen path applies | n/a: the rebuild runs inside the service under the opening principal | n/a: no stored format changes |
| `MEDULLA-ANN-INDEX-QUALITY-R004.1` | n/a: malformed model content is refused by the toolchain pin before any theorem runs | n/a: the theorem has no row dependency; the ANN rows it proves own their inputs | n/a: the distance function is a pure function in the model | n/a: a failed theorem fails the run; nothing partial lands | n/a: the check is deterministic over the model content | n/a: the check budget is set by the formal-verification family's pin row | n/a: a CI and test surface with no tenant scope | MEDULLA-ANN-INDEX-QUALITY-R004.1 (a metric change stales the verdict through the content-hash binding) |
| `MEDULLA-ANN-INDEX-QUALITY-R004.2` | n/a: malformed model content is refused by the toolchain pin before any theorem runs | n/a: the theorem has no row dependency; the ANN rows it proves own their inputs | n/a: the quantizer is a pure function in the model | n/a: a failed theorem fails the run; nothing partial lands | n/a: the check is deterministic over the model content | n/a: the check budget is set by the formal-verification family's pin row | n/a: a CI and test surface with no tenant scope | MEDULLA-ANN-INDEX-QUALITY-R004.2 (a quantizer change stales the verdict through the content-hash binding) |

## Row test entries

- `MEDULLA-ANN-INDEX-QUALITY-R004.1`: `tests/formal/test_metric_axioms.py::test_metric_axioms_hold` (planned): the theorem checks against the current model content; a planted axiom violation is rejected with FORMAL_CHECK_FAILED.
- `MEDULLA-ANN-INDEX-QUALITY-R004.2`: `tests/formal/test_quantizer_bound.py::test_reconstruction_within_declared_bound` (planned): the theorem checks against the current model content; a planted over-bound reconstruction is rejected with FORMAL_ORACLE_MISMATCH.
