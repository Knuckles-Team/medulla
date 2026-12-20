# Seam: evolution proposal metrics

Provider: medulla MEDULLA-ORCH-VOCAB-R010.100
Consumer: arbora ARBORA-OPS-R059
Writer of the joined record: meristem MERISTEM-HARNESS-CYCLE-R064

## Wire shape

Arbora sends the UQL statement `evolution_trace_metrics` of the `HARNESS_QUERIES` table through the engine client `uql`. The parameters name the proposal with its revision, and the prompt version and metric window with revision and digest. The tenant is the verified caller's and is never a parameter. Medulla reads the `EvolutionProgress`, `ProgramRevision` and `RunTrace` nodes of one snapshot. It returns the source traces in run order, the window digest, the coverage, the answer state and the metrics. A missing trace is never counted as zero.

## Refusal codes

`EVOLUTION_REVISION_UNKNOWN` for an unknown proposal, prompt or window revision. `EVOLUTION_DIGEST_MISMATCH` for a prompt or window digest that differs. `EVOLUTION_WINDOW_STALE` for a window that moved past the requested revision. `INVALID_ARGUMENT` for a missing or malformed parameter.

## Authoritative types

`crates/medulla-mutation-types-harness-metrics/src/evolution_metrics.rs` and the statement entry in `crates/medulla-mutation-types-harness-metrics/src/harness_metrics.rs`.

## Test vectors

The tests named by MEDULLA-ORCH-VOCAB-R010.100 are the vectors. The consumer proves its side against the same statement and parameters.
