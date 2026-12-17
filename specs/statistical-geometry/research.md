# MEDULLA-STATISTICAL-GEOMETRY — Research

## Grounding

- Caller: the semantic index mutation surface, `crates/medulla-semantic-index/src/semantic_ann_mutation.rs:59` (`SemanticStore::add_embedding`).
- Text stack: `crates/medulla-text/src/index.rs:40` (`TextIndex`), the CPU-only text surface the co-occurrence graph reads.
- Promotion gate: `crates/medulla-ann-codes/src/semantic_ann_codes/promotion.rs` (`evaluate_promotion`), row MEDULLA-UNIFIED-DATA-PLANE-R040.2.
- Recall oracle: `crates/medulla-ann/src/recall.rs:28` (`recall_at_k`) and `crates/medulla-ann/src/recall.rs:108` (`evaluate_recall`, ANN-versus-exact-flat fidelity over the same vectors).
- Version seam: `crates/medulla-ann/src/version.rs:32` (`EmbeddingVersion`).
- Epistemic surface: `crates/medulla-epistemic/src/evidence.rs:90` (`ResearchVerdict`) and `crates/medulla-epistemic/src/tms.rs:106` (belief-graph arguments).
- Ontology vocabulary: `crates/medulla-core/ontology/data_platform-v1.ttl:165` (`dp:EmbeddingSpace`, the class the planned shape annotations attach to) and `crates/medulla-core/ontology/geospatial-v1.ttl:165` (`geoLatitude`, a latitude property, not a shape). `calendar-v1.ttl` models calendar events and attendees and holds no cyclic-time vocabulary.
- Service: `crates/medulla-semantic-index-service/src/lib.rs:572` (`SemanticIndexService`).
- Promotion path: `crates/medulla-ann-codes/src/semantic_ann_codes/promotion.rs:1` calls `evaluate_promotion`, defined at `crates/medulla-catalog-source-types/src/embedding_promotion.rs:334`; the gate fires at S6 activation of a generation whose model id, digest or version changed.
- Spectral helpers: `crates/medulla-graph-algos/src/graph_algos/spectral.rs:1` (the spectral module the builder reuses).
- Embedder posture: row MEDULLA-DECISION-ENGINE-R614 (capability-card enrichment classifies with the configured embedder; the engine runs no text model of its own) and row MEDULLA-UNIFIED-DATA-PLANE-R651.7 (the chunk embedder behind one configured space).
- Pin: row MEDULLA-DECISION-ENGINE-R172.6 (embedding version pin and generation swap).
- Chunk encoding: row MEDULLA-FEDERATED-QUERY-R039.2 (document-chunk encoding and aggregation).
- Index hot path: rows MEDULLA-ANN-INDEX-QUALITY-R002 and MEDULLA-ANN-INDEX-QUALITY-R003 (the neighbour-selection and rebuild rows this family does not touch).
- Benchmark file: `crates/medulla-plan/benches/thresholds.json:1`, consumed by `scripts/bench_gate.py:1`.
- Source (1): the public preprint arXiv:2602.15029 (Karkada et al., ICML 2026), read from arXiv. Its claim — representation manifolds follow from translation symmetries in pairwise co-occurrence statistics — is a hypothesis here, benchmarked by MEDULLA-STATISTICAL-GEOMETRY-R001.1 (decision D-1).
- Source (2): "The Platonic Manifold" (Sharpe, Dec 2026), work in progress; code not public, not peer reviewed. Its coupled-oscillator technique informs the design vocabulary only; no number from it is adopted, and every claim the family uses is re-benchmarked here (decision D-2, row MEDULLA-STATISTICAL-GEOMETRY-R001.1).

## Assumptions

- A-1: The manifold geometry of source (1) (months on a circle, years on a curve, decodable city coordinates) transfers to medulla's co-occurrence statistics. Status: decided D-1. Decision: treat it as a hypothesis; the ship bar of MEDULLA-STATISTICAL-GEOMETRY-R001.1 decides adoption, and a miss is recorded as a falsification, never hidden.
- A-2: The coupled-oscillator map of source (2) can retrieve and align frozen representations. Status: decided D-2. Decision: use the technique as design inspiration only; every adopted claim is re-benchmarked with a negative control; no number from the source is cited anywhere in this family.
- A-3: The text stack is CPU-only Rust. Status: resolved-by-fact `crates/medulla-text/src/index.rs:40`. Decision: keep the coordinate path CPU-only, offline and bit-deterministic; a nondeterministic build refuses (COCO_NONDETERMINISTIC_OUTPUT).
- A-4: The crate split is in flight, so a new crate is forbidden. Status: decided D-3. Decision: every module lands inside an existing crate; this family adds no crate.
- A-5: The quantum propose-verify rows of the rq-specs lane are uncommitted in another lane. Status: decided D-4. Decision: the pairing of MEDULLA-STATISTICAL-GEOMETRY-R001.5 with those rows is stated in prose here; no row of this family Depends on them, so nothing dangles.

## Decisions

- D-1: Source (1) is a hypothesis, not a fact. The ship bar of the co-occurrence row decides adoption. Rejected: citing the paper's geometry as medulla's geometry without a benchmark.
- D-2: Source (2) informs technique vocabulary only. Rejected: adopting its reported numbers as baselines; the source is not peer reviewed and its code is not public.
- D-3: Modules land in existing crates while the split is in flight. Rejected: a new statistical-geometry crate, which the split would have to re-home.
- D-4: The quantum pairing stays prose. Rejected: a Depends on uncommitted rows, which would not resolve.
- D-5: The ship bar is relative — recall@10 at or above 90 percent of the configured embedder on the fixed public corpus. Rejected: an absolute recall floor, which a weak embedder would drag the bar down with it.

- D-6: The shape annotation lives on `dp:EmbeddingSpace` terms and carries its own fit bar; the engine ships no default bar. Rejected: one global bar, which a circle, a line and a decodable coordinate cannot share.
- D-7: The four missing thresholds are registered knobs with starting defaults, to be calibrated, not measured values; each is replaced by measurement before any live use: `geometry.min_graph_nodes` = 1000 (below it the spectral coordinates are not stable, COCO_GRAPH_TOO_SMALL), `geometry.extension_error_bound` = 0.05 relative L2 error of an extended coordinate against a full recompute on the fixture (NYSTROM_EXTENSION_ERROR_ABOVE_BOUND), `geometry.min_anchors` = the larger of 8 and the coordinate dimension (PROCRUSTES_ANCHORS_TOO_FEW), and the determinism tolerance is an absolute coordinate delta of 0 for the same input and seed. The ledger record id of R001.5 derives from the content digest of hypothesis, method, controls and claim, so a retried write stores the same record. Rejected: leaving the values to the implementer (a tester could not write a boundary case).

## Gap sweep

- crud: MEDULLA-STATISTICAL-GEOMETRY-R001.1, MEDULLA-STATISTICAL-GEOMETRY-R001.2 (coordinates are created and extended), MEDULLA-STATISTICAL-GEOMETRY-R001.5 (records are written).
- consumers: MEDULLA-STATISTICAL-GEOMETRY-R001.3, MEDULLA-STATISTICAL-GEOMETRY-R001.4 (the served reads and the quality gate).
- config: MEDULLA-STATISTICAL-GEOMETRY-R001.1 (the modality flag rides the existing knob config).
- docs: n/a: the docs land with the owning implementation rows; this lane is specs-only.
- observability: MEDULLA-STATISTICAL-GEOMETRY-R001.3, MEDULLA-STATISTICAL-GEOMETRY-R001.4 (fit quality and shape measurements are graph records).
- security-privacy: n/a: no new secret surface; coordinates derive from text the engine already ingests.
- performance: MEDULLA-STATISTICAL-GEOMETRY-R001.1, MEDULLA-STATISTICAL-GEOMETRY-R001.2 (the budgets and the benchmark keys).
- deploy: n/a: no new service; the modality flag ships with the rows above.
- non-goals: n/a: steering live language models is out of scope — model serving, not the database.

## Contradictions

- same-repo: none found beyond the recorded resolution below.
- C-1: MEDULLA-DECISION-ENGINE-R172.6 pins one embedding version per shard; a second embedder could read as a version conflict. Resolution: resolved by re-expressing the second space into the pinned reference frame, so the pin never moves and the aligned vectors inherit it.
- cross-repo-index: none found with the ID index set.
- constitution: none found; every row carries a Budget and a Benchmark clause as R-III requires.
- ecosystem-boundaries: none found; steering live language models is out of scope — model serving, not the database.

## Alternatives

- Train a small embedding model inside the engine. Rejected: the engine runs no text model of its own (MEDULLA-DECISION-ENGINE-R614); training adds a GPU path and a corpus freeze step this family refuses.
- Re-embed the whole index when the corpus grows. Rejected: MEDULLA-STATISTICAL-GEOMETRY-R001.2 exists to stop growth from re-embedding; a full rebuild moves every coordinate and invalidates every cached answer.
- Learn a second model to map between spaces. Rejected: a learned mapper adds a model to the registration path; the orthogonal fit is training-free and its quality is recorded.
- Store geometry results in a side table. Rejected: one graph store holds every epistemic fact; the shape records are graph records like the rest.
- Adopt the reported numbers of source (2) as baselines. Rejected: the source is work in progress, code not public and not peer reviewed; every adopted claim is re-benchmarked here with a negative control.

## Review

- Author: the sg-specs lane (Qwen4, opencode)
- Reviewer: independent review agent (not the author), 2026-12-17
- R-1: R001.3 cited `crates/medulla-ann-codes/src/semantic_index_service.rs:524`; that file does not exist, and `SemanticIndexService` is at `crates/medulla-semantic-index-service/src/lib.rs:572`. The row now cites the real path. Closed by: MEDULLA-STATISTICAL-GEOMETRY-R001.3
- R-2: The ship bar of R001.1 names `evaluate_recall`, which compares an ANN index to an exact flat index over the same vectors; it cannot measure recall@10 of one embedder against another, so COCO_BENCHMARK_BELOW_BAR had no instrument. The row now names a planned labelled-relevance harness. Closed by: MEDULLA-STATISTICAL-GEOMETRY-R001.1
- R-3: R001.4 read shapes "from the core ontologies" and Grounding called `calendar-v1.ttl` the cyclic time vocabulary. That file models calendar events and attendees, `geoLatitude` is a latitude property, and no ontology declares an embedding shape, so GEOMETRY_SHAPE_UNSUPPORTED and the months-on-a-circle test had no data. The row now adds the shape annotation as planned work on `dp:EmbeddingSpace`. Closed by: MEDULLA-STATISTICAL-GEOMETRY-R001.4 and decided D-6
- R-4: R001.4 triggered "when a space registers" through the promotion gate, but that gate fires only at activation of a generation with a changed model id, digest or version (`promotion.rs:1`). The Trigger now says so. Closed by: MEDULLA-STATISTICAL-GEOMETRY-R001.4
- R-5: GEOMETRY_FIT_BELOW_BAR named no bar. Fixed by the per-shape declared bar. Closed by: decided D-6
- R-6: Seven declared refusals (COCO_NONDETERMINISTIC_OUTPUT, COCO_BENCHMARK_BELOW_BAR, NYSTROM_SPACE_VERSION_MISMATCH, PROCRUSTES_ANCHORS_TOO_FEW, PROCRUSTES_DIM_MISMATCH, GEOMETRY_FIT_BELOW_BAR, LEDGER_CLAIM_UNLINKED) had no bound test. Each row now binds one more planned test. Closed by: MEDULLA-STATISTICAL-GEOMETRY-R001.5
- R-7: The failure-mode matrix cited R001.2 as the cover for a build-versus-insert race in R001.1, and R001.3 as the cover for an upgrade of R001.1; neither row says anything about either. The R001.1 cells now state the true reasons (`add_embedding` takes `&mut self`; the modality is additive and off by default). Closed by: MEDULLA-STATISTICAL-GEOMETRY-R001.1
- R-8: Four refusals have no threshold value anywhere: the minimum co-occurrence graph size (COCO_GRAPH_TOO_SMALL), the extension error bound (NYSTROM_EXTENSION_ERROR_ABOVE_BOUND), the minimum anchor count (PROCRUSTES_ANCHORS_TOO_FEW) and the determinism tolerance. A tester cannot write a boundary case without them. Closed by: decided D-7
- R-9: In the matrix, the R001.2 to R001.5 cells for partial failure, retry, timeout and authz cite the row itself, but those rows state no partial-failure, retry or authz behaviour (R001.3 persists a mapping and R001.5 writes records through a served path, both writes). The citations are self-reference, not cover. Closed by: decided D-7
