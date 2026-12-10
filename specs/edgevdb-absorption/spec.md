# MEDULLA-EDGEVDB-ABSORPTION — EDGEVDB comparative-absorption program (vector-index quality seams)

Part: eg.query — Query and Reasoning

Owner: Medulla. Cross-repo IDs: none (cites `MEDULLA-FEDERATED-QUERY` rows by stable ID; that spec owns the vector-retrieval and index-lifecycle contracts this program consumes).
Public provenance: spec-only change; no implementation lands with this spec. Source project: EDGEVDB (public Apache-2.0 C++17 device-scale vector database, `https://github.com/XformAI/EDGEVDB`), studied as a comparative-assimilation input; nothing in the engine build depends on it.

## Delivery mapping

Component: vector-index and retrieval subsystem (`crates/medulla-ann`, `crates/medulla-ann-codes`, `crates/medulla-graph-core`).

- Depends-on: `MEDULLA-FEDERATED-QUERY` (R007 semantic-index reconciliation, R008 edge-native text and vector search, R009 durable user-managed graph-index lifecycle, R039 mixed traversal-and-vector `k`-or-typed-shortfall, R040 filter-aware index scans; outcome FQR-07 owns the reopen/rebuild and typed partial-materialization posture).
- Extends: the HNSW construction path (`crates/medulla-ann/src/hnsw.rs`, `crates/medulla-ann/src/hnsw/search.rs`), the graph-traversal expansion hot path (`crates/medulla-graph-core/src/graph/core_expand.rs`), and the derived-index corruption trigger in the semantic-index service (`crates/medulla-semantic-index-service/src/lib.rs`).
- References: EDGEVDB `hnsw_index.cpp` (Algorithm 4 diversity selection, `VisitedListPool` generation marking), `sync_engine.cpp` (deferred), `BENCHMARKS.md` (honest negatives). Cited by public URL only; no source is vendored.
- Code: reuse of `crates/medulla-ann/src/hnsw/pruning.rs` (optional fail-closed `PrunePolicy`), `crates/medulla-kvcache/src/policy.rs` (dependency-generation marking precedent), `crates/medulla-ann/benches/recall.rs` (named benchmark), and the existing rebuildable-projection machinery of the semantic-index service.

## Outcome and scope

A comparative assimilation of EDGEVDB lands as three benchmark-backed, test-bound quality rows in the crates that already own the capability, plus a binding guardrail row and a recorded deferral. The engine is not a vector database this program would add — it already owns mature, default-build equivalents (HNSW + IVF-PQ/OPQ/SQ8-refine, BM25, hybrid RRF fusion, graph-boosted retrieval, token budgeting, fsync-authoritative redb persistence). What EDGEVDB contributes is three measured techniques medulla does not yet have: construction-side neighbor diversity, a generation-marked per-query scratch pool that removes hot-path allocation, and a corruption-triggered rebuild of derived indexes. Each lands behind its own acceptance bar; the program's do-not-absorb list is binding; the device-convergent sync question is recorded as deferred.

This contract covers the absorption program itself: which techniques are absorbed, their acceptance bars, the binding do-not-absorb list, the license and attribution posture, and the deferred record. It does not own the ANN capability contract — `MEDULLA-FEDERATED-QUERY` R007/R008/R009/R039/R040 and outcome FQR-07 remain the owners of vector-retrieval, index-lifecycle, and reopen/rebuild behavior; this program consumes them and adds quality and implementation rows beside them. It creates no second ANN stack, no second index registry, and no second checksum layer.

## User Scenarios & Testing

### User Story 1 - Vector search returns better recall at narrow ef without loosening the existing bar (Priority: P1)

As an engine maintainer, I want HNSW construction to select diverse neighbors so that approximate nearest-neighbor search keeps high recall even at a narrow `ef`, and I want the improvement measured against the bar the engine already enforces rather than asserted.

**Acceptance Scenarios**:

1. **Given** the recall benchmark fixture, **When** construction uses diversity-aware neighbor selection, **Then** recall@10 at narrow `ef` meets or exceeds the existing bar pattern (recall@10 >= 0.95 against brute force) with a measured improvement over the pre-change construction on the same fixture, reported by the named benchmark.
2. **Given** a served vector search under tenant, purpose and row-level-security prefilters, **When** the index was built with diversity selection, **Then** the prefilters and the `k`-or-typed-shortfall contract (R008, R039) are unchanged; only construction quality moved.
3. **Given** the optional fail-closed `PrunePolicy`, **When** it is not activated, **Then** construction and search behavior are identical to the pre-change path.

### User Story 2 - The hot path stops allocating per query (Priority: P2)

As an operator of a latency-sensitive engine, I want the ANN and graph-traversal hot paths to reuse worker-scoped scratch with generation marks so that steady-state queries do not allocate visit containers, and concurrent queries stay race-free with identical answers.

**Acceptance Scenarios**:

1. **Given** a worker scope, **When** many kNN queries run in sequence, **Then** the visited set and candidate heaps are reused from the pool with generation stamps and no per-query allocation of visit containers.
2. **Given** the same fixture before and after, **When** results are compared, **Then** the result set and ordering are identical (behavior invariance), and there is no public API change.
3. **Given** N concurrent queries sharing one pool, **When** they run, **Then** each query's visit marks are generation-scoped and independent; a stale mark from another query is impossible by construction.

### User Story 3 - A corrupt derived index rebuilds itself, bounded and audited (Priority: P2)

As an operator, I want a detected corruption of a derived index to trigger a bounded, audited rebuild from the authoritative shard state so that the engine recovers instead of staying dead, while never serving a possibly-corrupt generation and never weakening the fsync-authoritative persistence guarantee.

**Acceptance Scenarios**:

1. **Given** a derived index whose generation digest check detects corruption, **When** the index is opened or read, **Then** the corrupt generation is refused from serving and a rebuild is triggered that re-derives the index from the authoritative shard state.
2. **Given** a rebuild that cannot complete, **When** it fails, **Then** the engine keeps the typed refusal state and serves nothing from the corrupt generation; it never falls back to a possibly-corrupt graph.
3. **Given** the persistence layer, **When** this row lands, **Then** redb's `Durability::Immediate` fsync authority is unchanged and no per-store CRC-32 checksum layer is added.

### Edge Cases

- Diversity selection changes construction output: the recall/latency/footprint trade must be reported on the named benchmark, not merely asserted; a row that only claims a win without the benchmark does not land.
- Pool reuse across queries with different capacities: generation marks must not leak state between queries; a query never observes another query's visited set.
- The rebuild trigger fires during active writes: the rebuild re-derives from authoritative state and the existing index-lifecycle fence (R009) governs concurrency; the trigger never rewrites authoritative state.
- Scope creep: none of the do-not-absorb items (int8 quantized traversal, adaptive-ef experimental modes, a built-in hash-fallback embedder, the single-header C ABI / ctypes SDK layer) enters the engine through any row of this program.
- A `sorry`-bearing or digest-mismatched artifact is out of this program's scope entirely; it belongs to the justification and proof-receipt contracts, which this spec does not touch.

## Requirements

- **FR-001**: HNSW construction selects neighbors with a diversity-aware heuristic and incremental diverse-link accounting, measured by the named recall benchmark against the existing bar. Rows: `MEDULLA-EDGEVDB-ABSORPTION-R001`.
- **FR-002**: the ANN and graph-traversal hot paths reuse worker-scoped scratch with generation marking, eliminating per-query visit-container allocation with identical answers and no API change. Rows: `MEDULLA-EDGEVDB-ABSORPTION-R002`.
- **FR-003**: a detected corruption of a derived index triggers a bounded, audited rebuild from authoritative state, fail-closed, without a new checksum layer. Rows: `MEDULLA-EDGEVDB-ABSORPTION-R003`.
The binding do-not-absorb list and the license/attribution posture are program non-goals (see "Scope and interfaces"), not behaviour rows: they carry no `path::name` test and are tracked by SC-003 and the program-level landing scan in test-spec.md T-009.

## Success Criteria

- **SC-001**: the three named proofs pass: the recall benchmark reports the narrow-`ef` recall@10 band at or above the existing bar with measured improvement; the pooled-scratch invariance and concurrency tests pass; the corruption-injection test rebuilds and serves safely. Rows: `MEDULLA-EDGEVDB-ABSORPTION-R001`, `MEDULLA-EDGEVDB-ABSORPTION-R002`, `MEDULLA-EDGEVDB-ABSORPTION-R003`.
- **SC-002**: the no-duplicate-authority check stays green: one construction path, one pool type per worker scope, one rebuild trigger wiring into the existing rebuildable-projection machinery; no second ANN stack, no second index registry, no second checksum layer. Rows: `MEDULLA-EDGEVDB-ABSORPTION-R001`, `MEDULLA-EDGEVDB-ABSORPTION-R002`, `MEDULLA-EDGEVDB-ABSORPTION-R003`.
- **SC-003**: the program-level do-not-absorb landing scan is clean (no int8/adaptive-`ef`/fallback-embedder/C-ABI artifact enters `crates/medulla-ann`) and any copied code carries attribution (none is expected — the program is native re-implementation). Rows: `MEDULLA-EDGEVDB-ABSORPTION-R001`, `MEDULLA-EDGEVDB-ABSORPTION-R002`, `MEDULLA-EDGEVDB-ABSORPTION-R003`.

## Assumptions

- EDGEVDB is an input, not a dependency: no engine artifact references it at build or run time; absorption is algorithm-level under Apache-2.0, re-implemented natively in Rust.
- The existing CI recall bar (`recall_at_10_meets_target`, recall@10 >= 0.95 against brute force) and the `recall` benchmark remain the quality gates; the HNSW row adds a benchmark-backed bar beside them, it does not replace or relax the CI test.
- The semantic-index service's rebuildable-projection and reopen-state machinery is stable at landing time; if it changes, R003 changes with it.
- Device-convergent replication (LWW sync) stays deferred per the owner ruling of 2026-12-07; it reopens only as a new spec family behind a feature gate outside the default build, and is not a row of this program.

## Why a new spec

Searched the existing specs: `federated-query-and-reasoning` owns the reasoners, the vector-retrieval contract (R008), the durable index lifecycle (R009), the semantic-index reconciliation (R007), the mixed traversal-and-vector contract (R039), the filter-aware scans (R040), and the reopen/rebuild outcome (FQR-07), but it owns behavior guarantees, not an assimilation program: no row there names a construction-side diversity-selection quality bar, a hot-path allocation posture, or a corruption-triggered rebuild of derived indexes. The earlier comparative assimilation (HelixDB) landed as benchmark notes without spec rows; this program is its spec-tracked successor. No existing spec owns "the EDGEVDB absorption program"; this spec is the owner, and it cites rather than re-specifies the contracts it consumes.

## Scope and interfaces

Owned: the absorption program scope; the three quality rows and their acceptance bars; the binding do-not-absorb list; the license and attribution posture; the deferred-sync record. Cited, not re-specified: the vector-retrieval and index-lifecycle contracts (`MEDULLA-FEDERATED-QUERY-R007`, `R008`, `R009`, `R039`, `R040`), the reopen/rebuild outcome (FQR-07), and the persistence durability guarantee (`crates/medulla-persistence/src/redb_backend.rs`). Non-goals (the binding do-not-absorb list, SC-003): a new ANN stack; int8 quantized traversal and adaptive-`ef` experimental modes; a built-in hash-fallback embedder / ONNX path; the single-header C ABI / ctypes SDK layer; a quantization-mode change; a sync/replication product change (device-convergent LWW sync is deferred, plan.md D2); a per-store checksum layer; any change to the served query surfaces.

## Traceability

| Label | Rows | Design section | Test ID | Evidence |
|---|---|---|---|---|
| FR-001 | `MEDULLA-EDGEVDB-ABSORPTION-R001` | plan.md Phase 1: Design | T-001 | PENDING |
| FR-002 | `MEDULLA-EDGEVDB-ABSORPTION-R002` | plan.md Phase 1: Design | T-002 | PENDING |
| FR-003 | `MEDULLA-EDGEVDB-ABSORPTION-R003` | plan.md Phase 1: Design | T-003 | PENDING |
| SC-003 (guardrail Non-goals) | `MEDULLA-EDGEVDB-ABSORPTION-R001`, `MEDULLA-EDGEVDB-ABSORPTION-R002`, `MEDULLA-EDGEVDB-ABSORPTION-R003` | plan.md Decisions D1, D6; spec.md Non-goals | T-009, T-010 | PENDING |
