# MEDULLA-STATISTICAL-GEOMETRY — Statistical geometry

Owner: medulla. Cross-repo IDs: none.

## Delivery mapping

Component: Statistical geometry over the text, vector and epistemic stack
Part: eg.query.retrieve — Retrieval

## User Scenarios & Testing

### User Story 1 - A retrieval operator serves training-free coordinates (Priority: P1)

An operator enables statistical geometry on an ingested corpus.
The engine derives coordinates from co-occurrence alone: no model call, no GPU, deterministic.
The reason: a space that needs no training stays auditable, cheap and offline.

**Acceptance Scenarios**:

1. **Given** a corpus ingested with the statistical-geometry modality enabled, **When** the ingest commit completes, **Then** every document carries one coordinate vector served through the existing semantic index.
2. **Given** the same corpus built twice into two spaces, **When** both builds complete, **Then** the two coordinate sets are bit-identical.
3. **Given** a corpus too small for a stable co-occurrence graph, **When** the build runs, **Then** the engine refuses with COCO_GRAPH_TOO_SMALL and stores no coordinates.
4. **Given** a new document arrives after the first build, **When** the extension runs, **Then** the document gains coordinates while every existing coordinate keeps its exact value.

### User Story 2 - An operator switches embedders without reindexing (Priority: P1)

An operator registers a second embedder against a frozen reference frame.
One orthogonal rotation maps its vectors into the reference space, and the fit quality is recorded.
The reason: switching a model must not force a full reindex of every space.

**Acceptance Scenarios**:

1. **Given** a frozen reference frame and an anchor set above the floor, **When** the second space registers, **Then** the engine stores the rotation and its fit quality as graph records.
2. **Given** an anchor set below the floor, a dimension mismatch, or a fit below the threshold, **When** registration runs, **Then** the engine refuses and serves no mapping.
3. **Given** a shard pinned to one embedding version, **When** an aligned vector set is committed, **Then** the pin holds, because aligned vectors are re-expressed in the pinned frame.

### User Story 3 - A researcher records and falsifies a geometry claim (Priority: P2)

A researcher attaches an experiment record to a claim about the geometry.
The record carries hypothesis, method, negative controls and outcome, linked to the claim.
The reason: a geometry claim without controls is not knowledge; the ledger makes refutation visible.

**Acceptance Scenarios**:

1. **Given** a completed benchmark run for a statistical-geometry claim, **When** the record is written, **Then** the ledger stores hypothesis, method, negative controls and outcome linked to the claim.
2. **Given** a record with no negative control, **When** the write runs, **Then** the engine refuses with LEDGER_CONTROLS_MISSING.
3. **Given** an embedding space whose declared shapes are known, **When** the shape sweep runs, **Then** cyclic fit and linear decodability are measured and stored as graph records.

### Edge Cases

- A corpus below the graph floor refuses the build (COCO_GRAPH_TOO_SMALL); nothing is stored.
- A nondeterministic second build refuses (COCO_NONDETERMINISTIC_OUTPUT); the first build stands.
- An insert that arrives during a running build waits for the build; it never mutates coordinates mid-flight.
- An extension whose error exceeds the bound refuses (NYSTROM_EXTENSION_ERROR_ABOVE_BOUND); the document stays unextended.
- A second embedder with another dimension refuses registration (PROCRUSTES_DIM_MISMATCH); no mapping is stored.
- A declared shape the checker does not implement refuses the sweep (GEOMETRY_SHAPE_UNSUPPORTED); measurements stop at the unsupported structure.
- A ledger record whose claim link is missing refuses (LEDGER_CLAIM_UNLINKED); the record never stores.

## Requirements

- **FR-001** (row `MEDULLA-STATISTICAL-GEOMETRY-R001.1`): coordinates derive from co-occurrence alone, deterministically and offline, and the feature ships only at or past the stated retrieval bar.
- **FR-002** (row `MEDULLA-STATISTICAL-GEOMETRY-R001.2`): new documents extend into existing coordinates with zero drift, refusing above a stated error bound.
- **FR-003** (row `MEDULLA-STATISTICAL-GEOMETRY-R001.3`): one orthogonal rotation maps a second embedder into the reference frame, with recorded fit quality and refusal below the threshold.
- **FR-004** (row `MEDULLA-STATISTICAL-GEOMETRY-R001.4`): known ontology shapes are measured per space, and every measurement is stored as a graph record.
- **FR-005** (row `MEDULLA-STATISTICAL-GEOMETRY-R001.5`): every experiment record carries hypothesis, method, negative controls and outcome, linked to its claim.

## Success Criteria

- **SC-001** (rows `MEDULLA-STATISTICAL-GEOMETRY-R001.1` .. `MEDULLA-STATISTICAL-GEOMETRY-R001.5`): the bound tests of [test-spec.md](test-spec.md) pass for every row, and each row's benchmark key carries a recorded baseline.
- **SC-002** (row `MEDULLA-STATISTICAL-GEOMETRY-R001.1`): the stated bar holds — recall@10 of the co-occurrence coordinates reaches at least 90 percent of the configured embedder's recall@10 on the fixed public corpus; below it the feature stays off and the ledger records the miss.
- **SC-003** (row `MEDULLA-STATISTICAL-GEOMETRY-R001.2`): an insertion leaves every existing coordinate bit-identical, a maximum absolute delta of 0.
- **SC-004** (row `MEDULLA-STATISTICAL-GEOMETRY-R001.3`): the rotation keeps at least 95 percent of anchor cosine similarity; below it the mapping is refused.
- **SC-005** (row `MEDULLA-STATISTICAL-GEOMETRY-R001.5`): a ledger record without negative controls or claim link never stores.

## Assumptions

- The manifold geometry of source (1) is a hypothesis this family benchmarks, not a fact it adopts.
- Source (2) is work in progress; its technique informs the design, and no number from it is used.
- The engine adds no crate while the crate split is in flight.
- Every derived coordinate stays CPU-only, deterministic and offline.

## Why a new spec

Searched the existing specs: the ann-index-quality family owns the index hot
path (MEDULLA-ANN-INDEX-QUALITY-R002, MEDULLA-ANN-INDEX-QUALITY-R003) but names
no coordinate source; unified-data-plane owns the embedder commit and the
promotion gate (MEDULLA-UNIFIED-DATA-PLANE-R040.2, MEDULLA-UNIFIED-DATA-PLANE-R651.7);
federated-query owns chunk encoding (MEDULLA-FEDERATED-QUERY-R039.2);
decision-engine owns the embedding-version pin (MEDULLA-DECISION-ENGINE-R172.6)
and the no-model enrichment posture (MEDULLA-DECISION-ENGINE-R614);
research-competency plans the research vocabulary (MEDULLA-CQ-RESEARCH-R001).
No existing spec owns co-occurrence coordinates, stable insertion, cross-model
alignment, geometry-ontology consistency or a falsification ledger. This spec
is the owner; its rows extend the cited seams without changing them.

## Scope and interfaces

Owned: a statistical-geometry modality beside the configured embedder, its
insertion kernel, the alignment registration, the shape sweep and the ledger
record type. Public contracts: the semantic index mutation surface, the
promotion gate input, the epistemic evidence surface and the benchmark
thresholds file. Dependencies: medulla-text, medulla-semantic-index,
medulla-ann-codes, medulla-ann, medulla-epistemic, medulla-graph-algos.
Non-goals: steering live language models (model serving, not the database);
training any model; GPU paths; changing the embedding-version pin.

## Traceability

| Label | Rows | Design section | Test ID | Evidence |
|---|---|---|---|---|
| FR-001 | `MEDULLA-STATISTICAL-GEOMETRY-R001.1` | plan.md Phase 1: Design | T-001 | |
| FR-002 | `MEDULLA-STATISTICAL-GEOMETRY-R001.2` | plan.md Phase 1: Design | T-002 | |
| FR-003 | `MEDULLA-STATISTICAL-GEOMETRY-R001.3` | plan.md Phase 1: Design | T-003 | |
| FR-004 | `MEDULLA-STATISTICAL-GEOMETRY-R001.4` | plan.md Phase 1: Design | T-004 | |
| FR-005 | `MEDULLA-STATISTICAL-GEOMETRY-R001.5` | plan.md Phase 1: Design | T-005 | |
