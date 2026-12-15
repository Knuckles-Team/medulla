# MEDULLA-ANN-INDEX-QUALITY — Vector index hot-path scratch and derived-index recovery

Component: vector-index and retrieval subsystem (`crates/medulla-ann`, `crates/medulla-ann-codes`, `crates/medulla-graph-core`)
Part: eg.query.retrieve — Retrieval

## Delivery mapping

- Depends-on: `MEDULLA-FEDERATED-QUERY-R007` (semantic-index reconciliation), `MEDULLA-FEDERATED-QUERY-R008` (edge-native text and vector search), `MEDULLA-FEDERATED-QUERY-R009` (durable graph-index lifecycle), `MEDULLA-FEDERATED-QUERY-R039` (mixed traversal and vector `k` or typed shortfall).
- Extends: the ANN beam search (`crates/medulla-ann/src/hnsw/search.rs`), the traversal expansion (`crates/medulla-graph-core/src/graph/core_expand.rs`) and the semantic-index service (`crates/medulla-semantic-index-service/src/lib.rs`).
- Code: `crates/medulla-kvcache/src/policy.rs` (generation-marking precedent), `crates/medulla-persistence/src/redb_backend.rs` (durability authority).

## Outcome and scope

The engine already owns its vector stack: HNSW with diversity-aware neighbour selection (`select_neighbors`, `crates/medulla-ann/src/hnsw/search.rs`), quantized codes, hybrid fusion and a durable store. This spec adds three internal quality properties to that stack. First, the ANN beam and the traversal expansion stop allocating visit containers per query. Second, a detected corruption of a derived index starts a bounded, audited rebuild from authoritative state. Third, the `ivfflat` generation build runs as partition-scoped tasks under a bounded build budget, so a build never competes with query workers and a failed build leaves the previous generation active.

`MEDULLA-FEDERATED-QUERY` owns the retrieval contract, the index lifecycle and the reopen behaviour. This spec owns no served surface. It adds no second ANN stack, no second index registry and no checksum layer.

## User Scenarios & Testing

### User Story 1 - The hot path stops allocating per query (Priority: P1)

An operator of a latency-sensitive engine wants steady-state queries to reuse worker-scoped scratch. Concurrent queries must stay race-free and return identical answers.

**Acceptance Scenarios**:

1. **Given** a worker scope, **When** many kNN queries run in sequence, **Then** the visited set and the candidate heaps come from the pool and no visit container is allocated per query.
2. **Given** the same fixture before and after, **When** the results are compared, **Then** the result sets and their order are identical.
3. **Given** N concurrent queries on one pool, **When** they run, **Then** each query sees only its own generation-scoped marks.

### User Story 2 - A corrupt derived index rebuilds itself (Priority: P2)

An operator wants a detected corruption of a derived index to start a bounded, audited rebuild. The engine must never serve a possibly corrupt generation.

**Acceptance Scenarios**:

1. **Given** a derived index whose generation digest check fails, **When** the index is opened or read, **Then** the generation is refused and a rebuild re-derives it from authoritative shard state.
2. **Given** a rebuild that cannot complete, **When** it fails, **Then** the engine keeps the typed refusal and serves nothing from the corrupt generation.
3. **Given** the persistence layer, **When** the trigger lands, **Then** the store durability setting is unchanged and no per-store checksum layer exists.

### User Story 3 - A generation build stays inside its budget (Priority: P2)

An operator building an `ivfflat` generation over a large snapshot wants the build to run as per-partition tasks inside a bounded pool, so query workers keep their cores and a failed build never replaces a serving generation.

**Acceptance Scenarios**:

1. **Given** one source snapshot, **When** two builds run, the task path and the single-pass path, **Then** the merged generations carry identical codes and postings under the fixed build seed.
2. **Given** the bounded build pool, **When** a build runs, **Then** the pool width is the resolved training-thread count and no build task runs on the global pool query workers share.
3. **Given** a build that cannot complete, **When** it fails, **Then** the previously active generation keeps serving reads.

### Edge Cases

- Pool reuse across queries with different capacities: generation marks never leak state between queries.
- The rebuild trigger fires during active writes: the index-lifecycle fence of `MEDULLA-FEDERATED-QUERY-R009` governs concurrency, and the trigger never rewrites authoritative state.
- A query on a tenant with row-level-security prefilters: the prefilters and the `k` or typed shortfall contract do not change.

## Requirements

- **FR-001**: the ANN beam and the traversal expansion reuse worker-scoped scratch with generation marks, with identical answers and no API change. Rows: `MEDULLA-ANN-INDEX-QUALITY-R002`.
- **FR-002**: a detected corruption of a derived index starts a bounded, audited rebuild from authoritative state and fails closed. Rows: `MEDULLA-ANN-INDEX-QUALITY-R003`.
- **FR-003**: the `ivfflat` generation build runs as per-partition tasks under a bounded build budget, builds identically under the fixed seed, and never replaces a serving generation with a failed build. Rows: `MEDULLA-ANN-INDEX-QUALITY-R005`.

## Success Criteria

- **SC-001**: the pooled-scratch invariance and concurrency tests pass, and the bench shows zero steady-state visit-container allocations per query. Rows: `MEDULLA-ANN-INDEX-QUALITY-R002`.
- **SC-002**: the corruption-injection test refuses the corrupt generation, rebuilds it and serves safe reads afterwards. Rows: `MEDULLA-ANN-INDEX-QUALITY-R003`.
- **SC-003**: the task-path build produces the same generation as the single-pass build under the fixed seed, and a failed build leaves the previous generation serving. Rows: `MEDULLA-ANN-INDEX-QUALITY-R005`.

## Assumptions

- The semantic-index service keeps its rebuildable-projection and reopen machinery; if it changes, `MEDULLA-ANN-INDEX-QUALITY-R003` changes with it.
- The durability setting of `crates/medulla-persistence/src/redb_backend.rs` stays the persistence authority.

## Why a new spec

Searched `specs/`: `federated-query-and-reasoning` owns retrieval behaviour (`R007`, `R008`, `R009`, `R039`) but states no allocation property of the hot path, no corruption trigger for derived indexes, and no build budget for the `ivfflat` build. This spec states those three internal properties and cites the retrieval rows by ID.
