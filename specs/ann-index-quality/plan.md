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
crates/medulla-ann/benches/recall_qps.rs      new       recall and QPS receipts (R008, R010)
crates/medulla-ann/benches/datasets.json       new       pinned public datasets (R008)
crates/medulla-ann/src/simd.rs                 new       explicit SIMD kernels (R010)
crates/medulla-ann/src/hnsw/disk.rs            new       on-disk graph image (R011)
crates/medulla-semantic-index/src/semantic_ann_query.rs   existing  filtered path planner (R008, R009)
crates/medulla-handler-retrieve/src/secondary_indexes.rs        existing  index handle cache (R012)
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

### Competitive-gap rows (`MEDULLA-ANN-INDEX-QUALITY-R008`, `MEDULLA-ANN-INDEX-QUALITY-R009`, `MEDULLA-ANN-INDEX-QUALITY-R010`, `MEDULLA-ANN-INDEX-QUALITY-R011`, `MEDULLA-ANN-INDEX-QUALITY-R012`)

- `MEDULLA-ANN-INDEX-QUALITY-R008`: chosen design: one bench and one pure planner function; a second planner inside the engine is rejected because a pure function is testable without a server. Rejected: a recall number reported only from a synthetic uniform fixture is rejected, because it hides the difference between clustered and uniform data.
- `MEDULLA-ANN-INDEX-QUALITY-R009`: chosen design: the served routes call the library filtered paths that already exist; a new served index type is rejected because the library already walks with a predicate. Rejected: post-filtering the top-k of an unfiltered search is rejected, because a selective filter then returns short lists.
- `MEDULLA-ANN-INDEX-QUALITY-R010`: chosen design: kernels are chosen at run time behind the existing distance seam; compile-time target features are rejected because one released binary must run on every host. Rejected: a lossy quantized score without f32 rescoring is rejected, because it breaks the exact tie-break order.
- `MEDULLA-ANN-INDEX-QUALITY-R011`: chosen design: an immutable generation per build with a bounded page cache; in-place updates of a disk graph are rejected because a crash would leave a half-written graph. Rejected: keeping every vector in memory and quantizing it is rejected, because the 10^8 target needs the vectors on disk.
- `MEDULLA-ANN-INDEX-QUALITY-R012`: chosen design: one bounded handle cache keyed by graph incarnation; a handle held for the life of the process is rejected because it grows with the graph count. Rejected: closing indexes by a timer separate from hibernation is rejected, because two idle clocks disagree.

The seven answers above stay true: each row has one owner in this repository, adds no layer, and the state machines named in the rows are explicit.

## Phase 2: Task approach

[tasks.md](tasks.md) holds one task per active row, producer first.

## Complexity Tracking

None.

## Build contract

- Bound tests: `cargo nextest run -p medulla-ann`, `-p medulla-graph-core`, `-p medulla-ann-codes` with `--test-threads=4`.
- Lint and format: `cargo clippy -D warnings` on the touched crates and `cargo fmt --check`.
- Spec gates: the `spec` pre-push hook passes.
- `MEDULLA-ANN-INDEX-QUALITY-R008`: `cargo bench -p medulla-ann --bench recall_qps` and `cargo test -p medulla-semantic-index --lib filtered_path_switches_at_the_knob`.`
- `MEDULLA-ANN-INDEX-QUALITY-R009`: `python3 -m pytest tests/test_bench_helix_compare.py -k prefilter_served_gates` and `cargo test -p medulla-semantic-index --lib`.`
- `MEDULLA-ANN-INDEX-QUALITY-R010`: `cargo test -p medulla-ann --lib simd_and_scalar_orders_are_identical` and `cargo bench -p medulla-ann --bench recall_qps -- quantized`.`
- `MEDULLA-ANN-INDEX-QUALITY-R011`: `cargo test -p medulla-ann --features disk-index --lib crash_during_build_keeps_previous_generation` and `cargo bench -p medulla-ann --features disk-index --bench disk_index`.`
- `MEDULLA-ANN-INDEX-QUALITY-R012`: `cargo test -p medulla-handler-retrieve --lib hibernated_graphs_hold_no_index_memory`.`

## Production caller chain

- `R002`: `HnswIndex::search` (`crates/medulla-ann/src/hnsw.rs`) → `search_layer` (`crates/medulla-ann/src/hnsw/search.rs`); served traversal → `expand_hops` (`crates/medulla-graph-core/src/graph/core_expand.rs`). The per-query allocation is removed, not wrapped.
- `R003`: `SemanticIndexService::open` (`crates/medulla-ann-codes/src/semantic_index_service.rs`) → generation digest check → refusal → one rebuild trigger that re-derives from the owner table.
- `MEDULLA-ANN-INDEX-QUALITY-R008`: release bench group → `crates/medulla-ann/benches/recall_qps.rs` (new) → `HnswIndex::search_filtered` (`crates/medulla-ann/src/hnsw.rs`) and `IvfPq::search_filtered` (`crates/medulla-ann/src/ivfpq.rs`); served filtered kNN → `crates/medulla-semantic-index/src/semantic_ann_query.rs` → the new `choose_filtered_path`.
- `MEDULLA-ANN-INDEX-QUALITY-R009`: served `UnifiedQuery` → `crates/medulla-exec/src/exec.rs` rank operation → `crates/medulla-semantic-index/src/semantic_hnsw_query.rs` → `HnswIndex::search_filtered`; full-text rank with filter → `crates/medulla-handler-retrieve/src/secondary_indexes.rs` → `TextIndex::search_within` (`crates/medulla-text/src/index.rs`); restart → graph open → lazy index open in `secondary_indexes.rs`.
- `MEDULLA-ANN-INDEX-QUALITY-R010`: `HnswIndex::insert` and `HnswIndex::search` (`crates/medulla-ann/src/hnsw.rs`) → the distance seam `crates/medulla-ann/src/distance.rs` → the new kernel module; artifact load → `crates/medulla-ann/src/hnsw/artifact.rs`.
- `MEDULLA-ANN-INDEX-QUALITY-R011`: `SemanticIndexService::open` (`crates/medulla-ann-codes/src/semantic_index_service.rs`) → generation open → `CompactHnswIndex` (`crates/medulla-ann/src/hnsw/compact.rs`) over the new disk vector provider; offline build → the rebuild path of MEDULLA-ANN-INDEX-QUALITY-R003.
- `MEDULLA-ANN-INDEX-QUALITY-R012`: the idle sweep `offload_cold_tenants` (`crates/medulla-persistence/src/cold_offload.rs`) → `GraphCore::hibernate` (`crates/medulla-graph-core/src/graph/core_ledger.rs`) → the new index close hook in `crates/medulla-handler-retrieve/src/secondary_indexes.rs`; first search → the same module's lazy open → `crates/medulla-ann-codes/src/semantic_index_service.rs`.
- `R003`: `SemanticIndexService::open` (`crates/medulla-semantic-index-service/src/lib.rs`) → generation digest check → refusal → the existing rebuild of the same service.
- `R003`: `SemanticIndexService::open` (`crates/medulla-semantic-index-service/src/lib.rs`) → generation digest check → refusal → one rebuild trigger that re-derives from the owner table.

### Hardening decisions for 3.3.7 (rejected alternatives)

- R002: the scratch pools are already delivered; the row records the delivered shape. Rejected: one shared global pool behind a mutex, because concurrent queries would serialize on it.
- R003: a `DigestMismatch` variant separates a digest refusal from other corrupt state, so only a digest failure answers `SEMANTIC_INDEX_CORRUPT`. Rejected: mapping every `Corrupt` to the new code, because truncated rows and a bad digest need different operator action.
- R004.1: the declared metric set is the Euclidean distance, and `Metric::L2` is proved order-equivalent to it. Rejected: proving the triangle inequality for squared L2, cosine distance and negated inner product, because it is false for all three.
- R004.2: the bound is half a quantizer step over the reals, plus a float slack checked by the differential oracle of MEDULLA-FORMAL-VERIFICATION-R001.5. Rejected: proving the `f32` implementation inside the prover, because the prover models reals.
- R005: partition tasks append in input order, so the generation is byte-identical to the single pass. Rejected: appending in cell order, because it changes row ordinals and the persisted codes.
- R006: the typed query is a library entry and the served `SemanticSearch` stays `Vec<f32>`. Rejected: a dtype field on the served method, because it would change a released wire shape for no served caller.
- R007: the half element type applies to `FlatIndex` and `HnswIndex` with a version 4 HNSW artifact. Rejected: half storage in `IvfPq`, because its persisted form is the quantized artifact of `durable_codes.rs` and gains nothing from half rows.

## Cross-repo seams

None.
