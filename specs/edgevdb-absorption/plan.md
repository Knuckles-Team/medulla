# MEDULLA-EDGEVDB-ABSORPTION — Implementation plan

Governing spec: [spec.md](spec.md). Rows: [requirements.md](requirements.md).

## Summary

The engine already owns a mature, default-build vector stack (`crates/medulla-ann`: HNSW + IVF-PQ/OPQ/SQ8-refine, the optional fail-closed `PrunePolicy`, the named recall benchmark and CI recall bar) and a fsync-authoritative redb persistence layer. This program absorbs three measured EDGEVDB techniques that medulla does not yet have: construction-side neighbor diversity (R001), a generation-marked per-query scratch pool that removes hot-path allocation (R002), and a corruption-triggered bounded audited rebuild of derived indexes (R003). The live callers are the HNSW construction path (`HnswIndex::insert` → `select_neighbors`), the ANN kNN beam and `expand_hops` query paths, and the semantic-index service open/read path. The owners already exist (`medulla-ann`, `medulla-graph-core`, `medulla-ann-codes`, `medulla-persistence`); each row is a contained change in those crates reusing the existing selection, generation-marking, and rebuildable-projection machinery. No second ANN stack, index registry, or checksum layer is added. A binding do-not-absorb list and the license/attribution posture are recorded as non-goals (spec.md) and a success criterion (spec.md Success Criteria).

## Technical Context

- **Language/Version**: Rust (workspace edition).
- **Primary Dependencies**: workspace crates `medulla-ann`, `medulla-graph-core`, `medulla-ann-codes`, `medulla-persistence`, `medulla-kvcache` (generation-marking precedent only).
- **Storage**: the one native engine store (redb, `Durability::Immediate`); derived indexes are rebuildable projections; no second database and no new checksum layer.
- **Testing**: `cargo nextest` unit and crate tests (L1 to L3), `cargo bench` thresholds (L6) on the named recall benchmark; the rows name their proof level.
- **Target Platform**: Linux x86-64 server process.
- **Project Type**: library (native engine crates).
- **Performance Goals**: R001 states a recall@10 bar at narrow `ef` and names its benchmark; R002 states zero steady-state per-query visit-container allocation; R003 states a bounded rebuild. The budgets are the gate values (constitution R-III).
- **Constraints**: no public API, wire, or served-surface change; tenant/purpose/row-level-security prefilters and the `k`-or-typed-shortfall contract unchanged; fail-closed persistence and refusal posture unchanged; every wait bounded (constitution R-II).
- **Scale/Scope**: 3 rows; leaf rows are listed in [tasks.md](tasks.md).

## Constitution Check

- I to XXVI of the organization constitution: pass. Each row names caller chain, files, types, writes, dependencies and a test.
- III. Specs describe the current state only: pass. The rows cite the current construction, search, traversal and semantic-index code; git holds the history.
- R-I. Native Rust, only fact store: pass. No new store; EDGEVDB is an assimilation input, not a dependency; absorption is native Rust re-implementation.
- R-II. Every wait has a deadline: pass. The R003 rebuild is bounded and the existing reopen path already bounds materialization; no unbounded wait is introduced.
- R-III. Budgets and a benchmark per row: pass. R001 states the recall@10 bar and names `crates/medulla-ann/benches/recall.rs`; R002 states the allocation budget; R003 states the bounded rebuild.
- R-IV. Crates small, layered, hard cutover: pass. Each change stays inside its owning crate and calls only lower layers; no new crate and no cross-layer edge.

## Project Structure

```text
crates/medulla-ann/src/hnsw.rs                      existing, construction path edited (R001)
crates/medulla-ann/src/hnsw/search.rs              existing, select_neighbors + kNN beam edited (R001, R002)
crates/medulla-ann/src/hnsw/pruning.rs             existing, PrunePolicy reused unchanged (R001)
crates/medulla-ann/benches/recall.rs              existing, named benchmark (R001 acceptance)
crates/medulla-graph-core/src/graph/core_expand.rs existing, expand_hops edited (R002)
crates/medulla-ann-codes/src/semantic_index_service.rs  existing, corruption trigger wired (R003)
crates/medulla-kvcache/src/policy.rs              existing, generation-marking precedent (R002 reuse, not edited)
crates/medulla-persistence/src/redb_backend.rs    existing, Durability::Immediate authority (R003 reuse, not edited)
```

No new file is added by the implementation; the spec directory itself is the only addition this change lands.

## Phase 0: Research

No unknowns. Technical Context is fully resolved: the owning crates, the existing selection/generation/rebuild machinery, the named benchmark and the persistence authority are all present in the tree and cited by path. The comparative analysis that identified the three seams is summarized in [spec.md](spec.md) and [plan.md](plan.md) Decisions; no separate `research.md` is required.

## Phase 1: Design

Architecture, ownership, dependency direction, data flow and failure modes, answered per the design questions:

- **Owner**: each row is owned by its crate — R001 by `medulla-ann` (construction), R002 by `medulla-ann` and `medulla-graph-core` (search and traversal hot paths), R003 by `medulla-ann-codes` (semantic-index service). No new owner and no shared helper is extracted across a boundary.
- **Cohesion**: each row adds one contained behavior to one owner — a selection heuristic, a scratch pool, a trigger wiring. Nothing is co-located that serves a different master.
- **Dependency direction**: changes point down the layer model only (construction/search/traversal/service internals); no storage or query crate imports the server dispatch, and no crate depends on the root facade.
- **Interface depth**: no public interface changes. R001 and R002 are internal to construction/search; R003 is internal to the service open/read path. The narrowest possible surface moves.
- **Special cases**: diversity selection falls back to closest-first when diversity cannot be satisfied; the pool's generation stamp makes a stale mark impossible; the rebuild keeps the refusal state when it cannot complete; the optional `PrunePolicy` is unchanged when diversity selection is inactive.
- **State**: R001 adds per-node incremental accounting to construction; R002 adds worker-scoped scratch with a monotonic generation; R003 adds a refuse-then-rebuild transition through the existing reopen state. No new persistent state shape and no second source of truth.
- **Environment**: Linux x86-64 server process; the recall bench and the bound tests run in the crates' CI feature set.

Data flow and failure modes: R001 changes only how neighbors are chosen at insert time (a wrong choice lowers recall, which the named bench catches); R002 changes only where visit marks live (a leak between queries would be caught by the concurrency test); R003 changes only the response to a detected corruption (a failed rebuild keeps the fail-closed refusal, never serving a corrupt generation). R001 is a served-behaviour row in the sense that the served query path reads the index it builds; [quickstart.md](quickstart.md) names the scenario and test command that run its proof. No new type, ontology class or table is added, so no `data-model.md` is required; there is no cross-repo seam, so no `contracts/` directory is required.

## Phase 2: Task approach

[tasks.md](tasks.md) is generated from the three rows, producer first: an inventory-and-baseline task per row (T001, T004), then the implementation task (T002, T005, T007), then the proof task (T003, T006), then a program-level scan and evidence task (T008). Inventory and baseline tasks run in parallel with each other (`[P]`); implementation and proof tasks follow their producer. The guardrail landing scan is folded into T008 because it is a program-level check, not a row.

## Complexity Tracking

None. The Constitution Check passed; no violation is carried here. The simpler alternatives that were rejected are recorded in the Decisions below (native re-implementation over copying; trigger wiring over a checksum layer; benchmark-backed bars over asserted wins).

## Build contract

The change must meet the repository's real gates, with the exact commands:

- Recall acceptance (R001): `cargo bench -p medulla-ann --bench recall` reports recall@10 at narrow `ef` at or above the existing bar (`recall_at_10_meets_target`, >= 0.95 against brute force) with measured improvement over the recorded baseline.
- Bound tests (the three rows): `cargo nextest run -p medulla-ann`, `-p medulla-graph-core`, `-p medulla-ann-codes` with `--test-threads=4`; the named tests pass.
- Lint and format: `cargo clippy` with `-D warnings` over the touched crates and `cargo fmt --check` on the changed files; no scanner gaming and no duplicate implementation.
- Spec gates: `python3 scripts/check_public_specs.py` and the `spec` pre-push hook pass; the program-level do-not-absorb landing scan (spec.md Non-goals) is clean.
- No public API, wire, served-surface, dependency-manifest or lockfile change; the diff stays inside the owning crates and the spec directory.

## Production caller chain

- R001: index build and refresh call `HnswIndex::insert` (`crates/medulla-ann/src/hnsw.rs`) → `select_neighbors` (`crates/medulla-ann/src/hnsw/search.rs`) → neighbor assignment and reverse-link push (`crates/medulla-ann/src/hnsw.rs`); the effect boundary is the built index, read unchanged by `HnswIndex::search`. The obsolete closest-first-only selection is replaced, not aliased.
- R002: a served kNN reads through the ANN kNN beam (`crates/medulla-ann/src/hnsw/search.rs`) and a served traversal reads through `expand_hops` (`crates/medulla-graph-core/src/graph/core_expand.rs`); the effect boundary is worker-scoped scratch, invisible to callers. The obsolete per-query visit-container allocation is removed, not wrapped.
- R003: a derived-index open/read calls into the semantic-index service (`crates/medulla-ann-codes/src/semantic_index_service.rs`) → generation-digest check → refuse → the existing rebuildable-projection rebuild; the effect boundary is the derived index re-derived from authoritative shard state. No obsolete path is deleted; the trigger reuses the existing rebuild.

## Cross-repo seams

None. EDGEVDB is a public assimilation input (`https://github.com/XformAI/EDGEVDB`), not a dependency; nothing here crosses a repository boundary at build or run time. The rows consume `MEDULLA-FEDERATED-QUERY` contracts within the same repository and cite them by stable ID.

### Decisions

- **D1 — native re-implementation, not copying.** EDGEVDB is Apache-2.0; algorithm-level absorption is unrestricted, but the program re-implements natively in Rust guided by the public paper (Algorithm 4) and EDGEVDB's incremental-accounting idea, and copies no C++ source. Any copied code would require attribution; none is expected.
- **D2 — device-convergent sync (LWW) deferred.** EDGEVDB's sync engine (logical clocks, device-partitioned IDs, tombstones, idempotent delta re-application) is a coherent device-mesh design, but medulla's embedded engine is single-writer and its replication is raft + LSN pull-replica + outbox. Absorbing convergent sync would be a new spec family behind a feature gate outside the default build and an owner product decision. Per the owner ruling of 2026-12-07 it is not pursued; it is recorded so the program's scope is explicit and re-openable.
- **D3 — sequencing after the current release train.** The three rows are contained to `medulla-ann` / `medulla-graph-core` / the semantic-index service and do not touch the release train's crates; they land after the current release-train work completes unless the owner wants them in parallel.
- **D4 — no checksum layer.** R003 absorbs the trigger wiring, not a per-store checksum layer; redb's fsync authority is the stronger guarantee and stands.
- **D5 — benchmark-backed bars.** The spec standard requires a named benchmark for a performance row; R001 and R002 are accepted on measured benchmark/test evidence against a recorded baseline, with EDGEVDB's reported numbers as reference expectations, not gates.
- **D6 — do-not-absorb list is binding.** The program does not absorb int8 quantized traversal, adaptive-`ef` experimental modes, a built-in hash-fallback embedder / ONNX path, or the single-header C ABI / ctypes SDK layer (spec.md Non-goals); each is rejected with measured or ownership evidence.
