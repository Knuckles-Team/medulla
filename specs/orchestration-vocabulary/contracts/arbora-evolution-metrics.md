# Seam: evolution proposal metrics

Provider: medulla MEDULLA-ORCH-VOCAB-R010.100
Consumer: arbora ARBORA-OPS-R059

## Wire shape

Arbora sends the statement text `evolution_trace_metrics` through the engine client
`uql` (`Method::Uql` → `handle_uql` → `harness_query` → `handle_harness_metric` →
`handle_evolution_trace_metrics`). The join reads the `EvolutionProgress` node (written
upstream by the harness through the ordinary governed write,
MERISTEM-HARNESS-CYCLE-R064), the `ProgramRevision` node and the `RunTrace` nodes of
one RLS-filtered snapshot; a foreign tenant's nodes are outside the snapshot, so its
proposal reads as `EVOLUTION_REVISION_UNKNOWN`. The result is one `UqlResult::Rows`
with columns `value`, `numerator`, `denominator`: one row per source run id in stored
order (`id = "trace:<run id>"`, state `found` or `missing`), then one row per metric
(`id = "metric:<name>"`, unit `ratio`, state `measured` or `unknown`), then one answer
row carrying coverage, found count, source count, the `window_digest` (framed with
domain `eg/evolution-metric-window/v1`) and `observed_at_ms`, state `complete` or
`partial`. A missing trace is never counted as zero.

## Refusal codes

`EVOLUTION_REVISION_UNKNOWN` for an unknown proposal, prompt or window revision;
`EVOLUTION_DIGEST_MISMATCH` for a prompt or window digest that differs from the stored
one; `EVOLUTION_WINDOW_STALE` for a stored window revision above the query's.
`INVALID_ARGUMENT` for a missing parameter, a non-integer or negative revision, or a
digest `Digest256::parse` refuses. The three codes join `ServerErrorCode` and the `Uql`
entry of `EXACT_METHOD_ERRORS`.

## Authoritative types

`crates/medulla-mutation-types-harness-metrics/src/evolution_metrics.rs`
(`EvolutionTraceQuery`, `EvolutionTraceAnswer`, `EvolutionMetric`, `SourceTrace`,
`window_digest`); the `HARNESS_QUERIES` statement table; the `:EvolutionProgress`
class and its eight datatype properties in
`crates/medulla-core/ontology/orchestration-v1.ttl`.

## Test vectors

`crates/medulla-mutation-types-harness-metrics/src/evolution_metrics.rs::tests::answer_round_trips_through_rows`
and `::tests::missing_trace_is_partial_and_each_refusal_names_its_code` (L1);
`tests/orchestration/test_evolution_metrics_served.py::test_missing_trace_is_partial_not_zero`
(L4).
