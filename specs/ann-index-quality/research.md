# MEDULLA-ANN-INDEX-QUALITY research

## Techniques

- Generation-marked visit lists: a scratch array stores the generation stamp of the last query that visited each slot. A query bumps the stamp instead of clearing the array, so reuse costs nothing per query.
- Corruption-triggered rebuild: a derived index is a projection of authoritative state, so a failed digest check can safely drop the generation and re-derive it.
- Rejected technique: a per-store checksum layer. The store durability setting is already the persistence authority.

## Grounding

- Caller: `crates/medulla-ann/src/hnsw.rs:263` (`HnswIndex::search`) calls `search_layer` (`crates/medulla-ann/src/hnsw/search.rs:168`), which allocates its heaps at `:203` and `:204`.
- Caller: `crates/medulla-graph-core/src/graph/core_expand.rs:176` (`expand_hops`) allocates per-query maps at `:185` and `:208`.
- Entry point: `crates/medulla-ann-codes/src/semantic_index_service.rs:539` (`SemanticIndexService::open`), which only wraps `SemanticCodeStore::open`.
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

## Competitive techniques and target derivation (R008 to R012)

- Recall-throughput curves: a specialist vector engine publishes a recall-versus-queries-per-second curve per dataset, with a sweep of the beam width and the probe count, instead of one number. R008 does the same on three pinned public datasets and adds a filtered sweep at four selectivities. The starting targets come from the public curves of graph and quantized-list indexes on 10^6-vector sets: about 2,000 queries per second per 8 threads at recall 0.95 for 128 dimensions, scaled by 0.35 for 768 dimensions.
- Planner crossover: below a matching-set size the exact scan of the matching rows beats a graph walk, because the walk visits about `ef / selectivity` nodes. The knob default of 20,000 vectors is the size at which that walk cost equals an exact scan at 128 dimensions; the receipt measures it per release.
- Served path: the pinned reference run measured the served prefilter at 342 ms (vector) and 450 ms (text) against a library walk of well under 10 ms on the same data, so the cost sits in scan-then-rank, not in the index. The targets are the library latency plus a 5 ms transport floor.
- Quantization: an 8-bit scalar code gives 4 x less vector memory with a recall loss under 0.01 after rescoring the top 100; a 1-bit code gives 32 x less memory and needs a rescoring stage to reach 0.95.
- Disk-resident graphs: a graph image with vectors on solid-state storage and a page cache keeps one random read per visited node; the 10^8 target of 1,000 queries per second at 16 threads assumes about 40 page reads per query at 100,000 reads per second per device.
- Idle graphs: an index handle held per graph grows with the graph count; a bounded cache keyed by incarnation bounds descriptors and memory.

- MEDULLA-ANN-INDEX-QUALITY-R008: Recall-versus-throughput receipts on pinned public vector datasets. Closed by: MEDULLA-ANN-INDEX-QUALITY-R008
- MEDULLA-ANN-INDEX-QUALITY-R009: Served prefilter retrieval at the speed of the library. Closed by: MEDULLA-ANN-INDEX-QUALITY-R009
- MEDULLA-ANN-INDEX-QUALITY-R010: Explicit SIMD distance and 8-bit and binary vector quantization. Closed by: MEDULLA-ANN-INDEX-QUALITY-R010
- MEDULLA-ANN-INDEX-QUALITY-R011: On-disk vector index for collections larger than memory. Closed by: MEDULLA-ANN-INDEX-QUALITY-R011
- MEDULLA-ANN-INDEX-QUALITY-R012: Idle graphs hold no index memory. Closed by: MEDULLA-ANN-INDEX-QUALITY-R012

## Review

- Author: the spec hygiene authoring agent
- Reviewer: spec-readiness reviewer agent ANN-R
- R-1: R003 named `SemanticCodeError::code`, which does not exist; `code` lives on `SourceRefusal` and Corrupt maps to INTERNAL. Closed by: MEDULLA-ANN-INDEX-QUALITY-R003
- R-2: R003 said an existing service rebuild; the crate has none, only the owner-table re-derivation elsewhere. Closed by: decided D-2
- R-3: R002 allocation sites and the generation-stamp pattern were checked against the cited lines and hold. Closed by: MEDULLA-ANN-INDEX-QUALITY-R002
- R-4: The Contradictions line named an internal tool. Closed by: MEDULLA-ANN-INDEX-QUALITY-R003
