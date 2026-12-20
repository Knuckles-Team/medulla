# Seam: caller verdicts for contradiction and entity-match questions

Provider: medulla MEDULLA-DECISION-ENGINE-R700.9
Consumer: scion-sdk SCION-SOURCE-INGEST-R932

## Wire shape

The engine publishes the evaluate-only `Decide` question `verify_contradiction` (and, from `MEDULLA-UNIFIED-DATA-PLANE-R030.13`, `verify_entity_match`). The caller's model produces a verdict outside the engine. The caller sends it as the typed param `verdict` (`contradicts` or `compatible` for a contradiction pair, `same` or `different` for an entity pair) together with the param `pair_id` that a `BeliefRevise` answer or an entity resolution receipt named, and receives a sealed record. A later `BeliefRevise` request (or ingest batch) cites the record id; the engine reads the stored record, never the caller's claim of it. With no model bound the caller sends nothing and the engine keeps the deterministic result marked `unverified`. The SDK helper holds no catalog, heuristic or threshold, and returns the call-site fallback within 1 ms when no model is bound and after a 5 s model timeout.

## Refusal codes

The question refuses nothing new: a verdict that names no stored pair or no stored record is ignored and counted, so the fallback stands. Request-level refusals are the existing `PARAMETER_INVALID` and `ACCESS_DENIED` of `Decide`.

## Authoritative types

`PairVerdict` in `crates/medulla-decision-statistical-types/src/decision/verify_pair.rs` (new, by `MEDULLA-DECISION-ENGINE-R700.9`) and `QuestionKind::VerifyContradiction` in `crates/medulla-decision-statistical-types/src/decision/statistical/question_kind.rs`.

## Test vectors

The provider vector is the stub verifier of `tests/memory_temporal_served.rs::candidates_meet_recall_and_precision_with_and_without_a_verifier`: a verdict `contradicts` marks a record `verified`, `compatible` drops the pair, a foreign-tenant record id leaves it `unverified`. The consumer proves the same three cases with a stub model, a missing model and a model that times out.
