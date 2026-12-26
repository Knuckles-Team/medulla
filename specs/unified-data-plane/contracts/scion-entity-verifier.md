# Seam: caller verdicts for uncertain entity pairs

Provider: medulla MEDULLA-UNIFIED-DATA-PLANE-R030.13
Consumer: scion-sdk SCION-SOURCE-INGEST-R932

## Wire shape

A `facts` batch of `SourceIngest` returns, in the receipt, the pairs whose match probability lies in the verify band as `verification_requests` of `{pair_id, mention_label, node_id, probability}`. The extraction client asks its own model about each pair, sends the verdict (`same` or `different`) with the `pair_id` as the typed params of the `Decide` question `verify_entity_match`, receives a sealed record, and cites the record id in `verdicts` of the next `facts` batch. Coreference, the resolution of pronouns before extraction, stays in the extraction client (`SCION-SOURCE-INGEST-R931`) and the engine receives mentions that are already resolved or flagged. The helper holds no catalog, heuristic or threshold.

## Refusal codes

No new code. A verdict that names no stored record of the verified tenant is ignored and counted, so the pair follows the deterministic path; the request-level refusals are `PARAMETER_INVALID` and `ACCESS_DENIED`.

## Authoritative types

`PairVerifier`, `EntityVerdict` and `VerificationRequest` in `crates/medulla-handler-ingest-repository/src/source_ingestion/entity_resolve.rs`, and `QuestionKind::VerifyEntityMatch` in `crates/medulla-decision-statistical-types/src/decision/statistical/question_kind.rs`.

## Test vectors

The served test `tests/data_plane/test_entity_resolution_accuracy_served.py::test_precision_and_recall_with_and_without_a_verifier` and the fixture `entity_resolution_2k` are the vectors: a `same` verdict links the pair with `Verifier` approval, a `different` verdict splits it, a verdict of another tenant is ignored. The consumer proves the same three cases with a stub model, no model and a model that times out.
