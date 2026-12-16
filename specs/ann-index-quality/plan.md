# MEDULLA-ANN-INDEX-QUALITY — Implementation plan

Governing spec: [spec.md](spec.md). Rows: [requirements.md](requirements.md).

## Summary

The engine owns a default-build vector stack in `crates/medulla-ann` and a durable store. Construction already selects diverse neighbours (`select_neighbors`), so that row is retired. Two rows remain. `R002` moves the ANN beam and `expand_hops` to worker-scoped pooled scratch with generation marks. `R003` wires a detected derived-index corruption to the existing bounded rebuild of the semantic-index service. Each row is a contained change in the crate that owns the behaviour.

## Technical Context

- **Language/Version**: Rust (workspace edition).
- **Primary Dependencies**: workspace crates `medulla-ann`, `medulla-graph-core`, `medulla-ann-codes`; `medulla-kvcache` as the generation-marking precedent only.
- **Storage**: the one native engine store; derived indexes are rebuildable projections; no new checksum layer.
- **Testing**: `cargo nextest` unit and crate tests; the allocation bench for `R002`.
- **Target Platform**: Linux x86-64 server process.
- **Project Type**: library (native engine crates).
- **Performance Goals**: `R002` allows zero steady-state visit-container allocations per query; `R003` rebuilds inside the existing reopen bound.
- **Constraints**: no public API, wire or served-surface change; prefilters and the `k` or typed shortfall contract unchanged; every wait bounded.
- **Scale/Scope**: two active rows and one retired row.

## Constitution Check

- R-I. Native Rust, one fact store: pass. No new store.
- R-II. Every wait has a deadline: pass. The `R003` rebuild uses the bounded reopen path.
- R-III. Budgets and a benchmark per row: pass. `R002` states the allocation budget and its bench; `R003` states the bounded rebuild.
- R-IV. Small, layered crates: pass. Each change stays inside its owning crate and calls only lower layers.

## Project Structure

```text
crates/medulla-ann/src/hnsw/search.rs                   search_layer edited (R002)
crates/medulla-graph-core/src/graph/core_expand.rs      expand_hops edited (R002)
crates/medulla-semantic-index-service/src/lib.rs  corruption trigger wired (R003)
crates/medulla-ann-codes/src/semantic_ann_codes.rs      SEMANTIC_INDEX_CORRUPT code (R003)
```

## Phase 0: Research

Unknowns: the first-cut pool ownership and the corruption signal. Both are resolved in [research.md](research.md).

## Phase 1: Design

- **Owner.** `R002` belongs to `medulla-ann` and `medulla-graph-core`; `R003` belongs to `medulla-ann-codes`.
- **Cohesion.** The pool lives beside each hot path; the trigger lives beside the existing rebuild. Nothing that changes for another reason moves in.
- **Dependency direction.** All changes stay inside their crates and point down the layer model.
- **Interface depth.** none: no public interface changes, and each pool is concrete code in its own hot path.
- **Special cases.** A generation stamp makes stale marks impossible, so no per-query clear exists. A failed rebuild keeps the same refusal as a corrupt generation.
- **State.** `R003` reuses the reopen state of `MEDULLA-FEDERATED-QUERY-R009`; no new state machine.
- **Environment.** none: the rows add no knob.

## Phase 2: Task approach

[tasks.md](tasks.md) holds one task per active row, producer first.

## Complexity Tracking

None.

## Build contract

- Bound tests: `cargo nextest run -p medulla-ann`, `-p medulla-graph-core`, `-p medulla-ann-codes` with `--test-threads=4`.
- Lint and format: `cargo clippy -D warnings` on the touched crates and `cargo fmt --check`.
- Spec gates: the `spec` pre-push hook passes.

## Production caller chain

- `R002`: `HnswIndex::search` (`crates/medulla-ann/src/hnsw.rs`) → `search_layer` (`crates/medulla-ann/src/hnsw/search.rs`); served traversal → `expand_hops` (`crates/medulla-graph-core/src/graph/core_expand.rs`). The per-query allocation is removed, not wrapped.
- `R003`: `SemanticIndexService::open` (`crates/medulla-semantic-index-service/src/lib.rs`) → generation digest check → refusal → the existing rebuild of the same service.
- `R003`: `SemanticIndexService::open` (`crates/medulla-semantic-index-service/src/lib.rs`) → generation digest check → refusal → one rebuild trigger that re-derives from the owner table.

## Cross-repo seams

None.
