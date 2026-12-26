# MEDULLA-ANN-INDEX-QUALITY research

## Techniques

- Generation-marked visit lists: a scratch array stores the generation stamp of the last query that visited each slot. A query bumps the stamp instead of clearing the array, so reuse costs nothing per query.
- Corruption-triggered rebuild: a derived index is a projection of authoritative state, so a failed digest check can safely drop the generation and re-derive it.
- Rejected technique: a per-store checksum layer. The store durability setting is already the persistence authority.

## Gap analysis — columnar-format lessons

The 2026-12-15 lane read six lessons from a former maintainer's write-up about an open columnar machine-learning data format and checked each against what this repository does. Verdicts: already met (with a citation), partly met (the met part and the missing part), or missing. A row was filed only where a caller of this engine reaches the gap. Product names appear in the source list at the end of this section because this section is research, not row text.

- L1 — a complete columnar type system: PARTLY MET, no row. The engine keeps a deliberately closed internal cell type set (`ColumnType` at `crates/medulla-tables/src/schema.rs:64`; the comment at `:91` states the set is deliberately small) and a tensor dtype set (`DType` at `crates/medulla-tensor/src/tensor.rs:14`), and interoperates through the official Arrow crate at the boundaries (root `Cargo.toml` `arrow = 58.4`; fixed-size-list wire values in the SQL UDF surface; Parquet I/O at `crates/medulla-lake/src/parquet_io.rs`). No caller experiences a defect, and adopting Arrow as the internal storage type would rewrite the table layer with no served behaviour gained.
- L2 — official arrow-rs and DataFusion, not forks: ALREADY MET, no row. Root `Cargo.toml` pins `arrow = 58.4` and `datafusion = 54` from crates.io; `vendor/zstd-parent-patches` are byte-identical registry snapshots recorded in `.config/third-party-sources.toml`, used as a private security remediation, not forks.
- L3 — a disk-persisted, IVF-first vector index: PARTLY MET, row filed. The durable side exists: quantized codes encode to and decode from a persisted artifact and load without rebuild (`crates/medulla-ann/src/durable_codes.rs:35` and `:53`), and a generation activates atomically (`crates/medulla-table-store/src/tables/ann_authority/generation.rs:84`). The missing part is the build decomposition: `IvfPq::add` encodes on the unbounded global rayon pool (`crates/medulla-ann/src/ivfpq.rs:264`) and `AnnGeneration::build` is one monolithic in-process step, so a build cannot run as per-partition tasks under a budget. Filed as `MEDULLA-ANN-INDEX-QUALITY-R005`.
- L4 — the index is part of the versioned table format: PARTLY MET, no row. Coverage records exist: the generation carries `built_epoch`, `max_rowid` and the folded delta (`crates/medulla-table-store/src/tables/ann_authority/generation.rs:48` to `:56`); the index status carries staleness, change epoch and lag (`crates/medulla-table-store/src/tables/ann_authority.rs:348` to `:368`); a serve receipt records the epoch served (`crates/medulla-table-store/src/tables/ann_authority/serve.rs:73` to `:79`). Correctness is kept by re-scoring every candidate against its current cell, and `MEDULLA-FEDERATED-QUERY-R009` governs safe fallback when a needed generation is unavailable. The structural delta — index state living inside the table's own versioned record so a time-travel read could consult the index that covered that version — has no caller today: UQL has no vector operator (`crates/medulla-uql/src/grammar.rs`), the ANN request carries no version (`AnnTopKRequest` at `crates/medulla-table-store/src/tables/ann_authority/serve.rs:33`), and the lake tier materializes series points, not user-table vectors (`crates/medulla-server-lake/src/lake/mod.rs:551`). A row would mandate a capability no served surface demands, so none was filed.
- L5 — fixed-size lists as one physical column: PARTLY MET, row filed in the engine-parity family. Vector cells are first-class (`ColumnType::Vector(dim)` at `crates/medulla-tables/src/schema.rs:64`; the write-time dimension check at `:1877`) but stored per row inside the msgpack row blob (`Cell::Vector(Vec<f32>)` at `:1750`; `decode_stored` at `crates/medulla-table-catalog/src/layout.rs:121`), so every ANN probe and rebuild pays a per-row decode and allocation. Filed as `MEDULLA-ENGINE-PARITY-R022` in that family's register.
- L6 — column-level evolution without rewrite: ALREADY MET, no row. `SchemaMigrationOperation::AddColumn` adds the column to the shape and pushes it positionally (`crates/medulla-tables/src/migration.rs:133` and `:213`); the lake tier has `evolve_add_column` (`crates/medulla-lake/src/schema.rs:181`); an embedding binding does one bounded backfill on enable and nothing re-embeds afterwards (`crates/medulla-table-catalog/src/embedding_binding.rs:346`).

Sources — the lane's five records, cited here only:

- https://lance.org/format/table/schema/
- https://lance.org/format/index/vector/
- https://lance.org/format/index/
- https://www.lancedb.com/blog/columnar-file-readers-in-depth-structural-encoding
- https://www.lancedb.com/blog/how-lancedb-accelerates-vector-search-at-10-billion-scale

## Grounding

- Caller: `crates/medulla-ann/src/hnsw.rs:263` (`HnswIndex::search`) calls `search_layer` (`crates/medulla-ann/src/hnsw/search.rs:168`), which allocates its heaps at `:203` and `:204`.
- Caller: `crates/medulla-graph-core/src/graph/core_expand.rs:176` (`expand_hops`) allocates per-query maps at `:185` and `:208`.
- Entry point: `crates/medulla-semantic-index-service/src/lib.rs:573` (`SemanticIndexService::open`).
- Entry point: `crates/medulla-semantic-index-service/src/lib.rs` (`SemanticIndexService::open`), which only wraps `SemanticCodeStore::open`.
- Mapping: `crates/medulla-handler-retrieve/src/semantic_index_runtime.rs:137` maps `SemanticCodeError::Corrupt` to INTERNAL today.
- Data store: the corrupt-content error `SemanticCodeError::Corrupt` at `crates/medulla-ann-codes/src/semantic_ann_codes.rs:123`, with codes at `:152`.
- Existing row: `crates/medulla-ann/src/hnsw/search.rs:70` (`select_neighbors`) already delivers diverse neighbour selection, which retires `MEDULLA-ANN-INDEX-QUALITY-R001`.
- Existing rows: `MEDULLA-FEDERATED-QUERY-R007`, `MEDULLA-FEDERATED-QUERY-R008`, `MEDULLA-FEDERATED-QUERY-R009`, `MEDULLA-FEDERATED-QUERY-R039`.
- Caller: `AnnGeneration::build` (`crates/medulla-table-store/src/tables/ann_authority/generation.rs:84`) builds one generation in a single in-process step; it calls `IvfPq::train_with` (`crates/medulla-ann/src/ivfpq.rs:153`), which runs inside `cluster::run_in_pool` (`:160`), then `IvfPq::add` (`:264`), which encodes on the global rayon pool.
- Caller: `IvfPq::rebuild_postings` (`crates/medulla-ann/src/ivfpq.rs:309`) rebuilds the postings in place after a build.
- Data store: the persisted artifact encoding `encode`/`decode` (`crates/medulla-ann/src/durable_codes.rs:35` and `:53`) — the format `MEDULLA-ANN-INDEX-QUALITY-R005` keeps unchanged.
- Existing row: `MEDULLA-ANN-INDEX-QUALITY-R003` reuses the same build for its corruption rebuild.

## Assumptions

- A-1: Diverse neighbour selection is already in construction. Status: resolved-by-fact `crates/medulla-ann/src/hnsw/search.rs:70`. Decision: retire `R001`.
- A-2: Each worker owns its pool. Status: decided D-1. Decision: the pool is worker-scoped, so no lock guards it.
- A-3: A corrupt generation has a typed signal. Status: resolved-by-fact `crates/medulla-ann-codes/src/semantic_ann_codes.rs:123`. Decision: `R003` maps the signal to `SEMANTIC_INDEX_CORRUPT`.
- A-4: The service has no rebuild entry of its own. Status: decided D-2. Decision: `R003` adds one trigger and reuses the owner-table re-derivation.
- A-5: The build is the only writer of derived index state, and a generation activates only as a whole. Status: resolved-by-fact `crates/medulla-table-store/src/tables/ann_authority/generation.rs:11` to `:15` (immutable once activated) and `crates/medulla-table-store/src/tables/ann_authority.rs:331` (the live generation swaps only on success). Decision: partition tasks write only the generation under construction.
- A-6: A bounded build pool width already has a resolution. Status: resolved-by-fact `crates/medulla-ann/src/ivfpq.rs:160` (`params.cluster.resolved_threads()`). Decision: the bounded build pool takes that same width; `R005` adds no knob.

## Gap sweep

- crud: n/a: the rows add no stored record
- consumers: MEDULLA-ANN-INDEX-QUALITY-R002, MEDULLA-ANN-INDEX-QUALITY-R005
- config: n/a: the rows add no knob
- docs: n/a: the spec and the quickstart document the change
- observability: MEDULLA-ANN-INDEX-QUALITY-R003
- security-privacy: n/a: no served surface or authorization check changes
- performance: MEDULLA-ANN-INDEX-QUALITY-R002, MEDULLA-ANN-INDEX-QUALITY-R005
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
- D-3: `R005` decomposes the build by coarse partition, because assignment and residual encoding are independent per partition once the trained space exists; the merge is deterministic under the fixed seed.
- D-4: `R005` runs the build inside a dedicated bounded pool at the resolved training-thread width, so a build never competes with query workers and no new knob exists.

## Alternatives

- A per-query clear of one shared visited array. Rejected: it costs a full pass per query and races under concurrency.
- A per-store checksum layer. Rejected: the store durability setting is the persistence authority.
- Filing the two rows as children of `MEDULLA-FEDERATED-QUERY`. Rejected: that spec states served retrieval behaviour, and these rows are internal hot-path and recovery properties.
- Distributing build tasks across machines for `R005`. Rejected: the single-node build is the normal deployment; partition-scoped tasks inside one bounded pool deliver the same decomposition without a distribution layer.
- Running the `R005` build on the global pool with a concurrency semaphore. Rejected: the tasks would still compete with query workers for the same pool, which is the defect the row removes.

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
- Note: the 2026-12-15 lane ran without a second agent (the lane forbids parallel sessions), so the readiness gate (`PIPELINES_READINESS_BLOCKING=1 pipelines-hook spec`) stands in for an independent review of the `R005` items; every citation added for `R005` was re-checked against the cited line.
