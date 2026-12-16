# MEDULLA-ANN-INDEX-QUALITY research

## Techniques

- Generation-marked visit lists: a scratch array stores the generation stamp of the last query that visited each slot. A query bumps the stamp instead of clearing the array, so reuse costs nothing per query.
- Corruption-triggered rebuild: a derived index is a projection of authoritative state, so a failed digest check can safely drop the generation and re-derive it.
- Rejected technique: a per-store checksum layer. The store durability setting is already the persistence authority.

## Grounding

- Caller: `crates/medulla-ann/src/hnsw.rs:263` (`HnswIndex::search`) calls `search_layer` (`crates/medulla-ann/src/hnsw/search.rs:168`), which allocates its heaps at `:203` and `:204`.
- Caller: `crates/medulla-graph-core/src/graph/core_expand.rs:176` (`expand_hops`) allocates per-query maps at `:185` and `:208`.
- Entry point: `crates/medulla-semantic-index-service/src/lib.rs:573` (`SemanticIndexService::open`).
- Entry point: `crates/medulla-semantic-index-service/src/lib.rs` (`SemanticIndexService::open`), which only wraps `SemanticCodeStore::open`.
- Mapping: `crates/medulla-h-retrieve/src/semantic_index_runtime.rs:137` maps `SemanticCodeError::Corrupt` to INTERNAL today.
- Data store: the corrupt-content error `SemanticCodeError::Corrupt` at `crates/medulla-ann-codes/src/semantic_ann_codes.rs:123`, with codes at `:152`.
- Existing row: `crates/medulla-ann/src/hnsw/search.rs:70` (`select_neighbors`) already delivers diverse neighbour selection, which retires `MEDULLA-ANN-INDEX-QUALITY-R001`.
- Existing rows: `MEDULLA-FEDERATED-QUERY-R007`, `MEDULLA-FEDERATED-QUERY-R008`, `MEDULLA-FEDERATED-QUERY-R009`, `MEDULLA-FEDERATED-QUERY-R039`.

## Assumptions

- A-1: Diverse neighbour selection is already in construction. Status: resolved-by-fact `crates/medulla-ann/src/hnsw/search.rs:70`. Decision: retire `R001`.
- A-2: Each worker owns its pool. Status: decided D-1. Decision: the pool is worker-scoped, so no lock guards it.
- A-3: A corrupt generation has a typed signal. Status: resolved-by-fact `crates/medulla-ann-codes/src/semantic_ann_codes.rs:123`. Decision: `R003` maps the signal to `SEMANTIC_INDEX_CORRUPT`.
- A-4: The service has no rebuild entry of its own. Status: decided D-2. Decision: `R003` adds one trigger and reuses the owner-table re-derivation.

## Gap sweep

- crud: n/a: the rows add no stored record
- consumers: MEDULLA-ANN-INDEX-QUALITY-R002
- config: n/a: the rows add no knob
- docs: n/a: the spec and the quickstart document the change
- observability: MEDULLA-ANN-INDEX-QUALITY-R003
- security-privacy: n/a: no served surface or authorization check changes
- performance: MEDULLA-ANN-INDEX-QUALITY-R002
- deploy: n/a: library change only
- non-goals: n/a: no served surface, quantization mode or replication change is in scope

## Contradictions

- same-repo: none found; `MEDULLA-FEDERATED-QUERY-R009` owns the reopen state and `R003` reuses it
- cross-repo-index: none found; no row of another repository claims `SEMANTIC_INDEX_CORRUPT` or the visit pool
- constitution: none found
- ecosystem-boundaries: none found; medulla owns retrieval and storage

## Decisions

- D-1: The visit pool is worker-scoped and lock-free, so one query never reads another query's marks.
- D-2: `R003` adds one rebuild trigger that re-derives from the owner table, because the service has no rebuild entry.

## Alternatives

- A per-query clear of one shared visited array. Rejected: it costs a full pass per query and races under concurrency.
- A per-store checksum layer. Rejected: the store durability setting is the persistence authority.
- Filing the two rows as children of `MEDULLA-FEDERATED-QUERY`. Rejected: that spec states served retrieval behaviour, and these rows are internal hot-path and recovery properties.

## Review

- Author: the spec hygiene authoring agent
- Reviewer: spec-readiness reviewer agent ANN-R
- R-1: R003 named `SemanticCodeError::code`, which does not exist; `code` lives on `SourceRefusal` and Corrupt maps to INTERNAL. Closed by: MEDULLA-ANN-INDEX-QUALITY-R003
- R-2: R003 said an existing service rebuild; the crate has none, only the owner-table re-derivation elsewhere. Closed by: decided D-2
- R-3: R002 allocation sites and the generation-stamp pattern were checked against the cited lines and hold. Closed by: MEDULLA-ANN-INDEX-QUALITY-R002
- R-4: The Contradictions line named an internal tool. Closed by: MEDULLA-ANN-INDEX-QUALITY-R003
