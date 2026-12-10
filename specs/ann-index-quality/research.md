# MEDULLA-ANN-INDEX-QUALITY research

## Techniques

- Generation-marked visit lists: a scratch array stores the generation stamp of the last query that visited each slot. A query bumps the stamp instead of clearing the array, so reuse costs nothing per query.
- Corruption-triggered rebuild: a derived index is a projection of authoritative state, so a failed digest check can safely drop the generation and re-derive it.
- Rejected technique: a per-store checksum layer. The store durability setting is already the persistence authority.

## Grounding

- Caller: `crates/medulla-ann/src/hnsw.rs:263` (`HnswIndex::search`) calls `search_layer` (`crates/medulla-ann/src/hnsw/search.rs:168`), which allocates its heaps at `:203` and `:204`.
- Caller: `crates/medulla-graph-core/src/graph/core_expand.rs:176` (`expand_hops`) allocates per-query maps at `:185` and `:208`.
- Entry point: `crates/medulla-ann-codes/src/semantic_index_service.rs:539` (`SemanticIndexService::open`).
- Data store: the corrupt-content error `SemanticCodeError::Corrupt` at `crates/medulla-ann-codes/src/semantic_ann_codes.rs:123`, with codes at `:152`.
- Existing row: `crates/medulla-ann/src/hnsw/search.rs:70` (`select_neighbors`) already delivers diverse neighbour selection, which retires `MEDULLA-ANN-INDEX-QUALITY-R001`.
- Existing rows: `MEDULLA-FEDERATED-QUERY-R007`, `MEDULLA-FEDERATED-QUERY-R008`, `MEDULLA-FEDERATED-QUERY-R009`, `MEDULLA-FEDERATED-QUERY-R039`.

## Assumptions

- A-1: Diverse neighbour selection is already in construction. Status: resolved-by-fact `crates/medulla-ann/src/hnsw/search.rs:70`. Decision: retire `R001`.
- A-2: Each worker owns its pool. Status: decided D-1. Decision: the pool is worker-scoped, so no lock guards it.
- A-3: A corrupt generation has a typed signal. Status: resolved-by-fact `crates/medulla-ann-codes/src/semantic_ann_codes.rs:123`. Decision: `R003` maps the signal to `SEMANTIC_INDEX_CORRUPT`.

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
- cross-repo-index: none found with `pipelines-hook spec-id-index`
- constitution: none found
- ecosystem-boundaries: none found; medulla owns retrieval and storage

## Alternatives

- A per-query clear of one shared visited array. Rejected: it costs a full pass per query and races under concurrency.
- A per-store checksum layer. Rejected: the store durability setting is the persistence authority.
- Filing the two rows as children of `MEDULLA-FEDERATED-QUERY`. Rejected: that spec states served retrieval behaviour, and these rows are internal hot-path and recovery properties.

## Review

- Author: the spec hygiene authoring agent
- Reviewer: pending
