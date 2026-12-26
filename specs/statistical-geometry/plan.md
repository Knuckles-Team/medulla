# MEDULLA-STATISTICAL-GEOMETRY — Implementation plan

Governing spec: [spec.md](spec.md). Rows: [requirements.md](requirements.md).

## Summary

This family makes representation geometry an auditable engine capability.
The engine derives coordinates from term co-occurrence alone — no model call,
CPU-only, deterministic, offline — and extends them to new documents without
moving a single existing coordinate, so the index never re-embeds on growth.
A frozen reference frame maps a second embedder into one space by orthogonal
Procrustes, recorded with its fit quality. Known ontology shapes — cyclic,
ordinal, spatial, hierarchical — are measured per space and stored as graph
records, a quality gate for any embedder the engine serves. Every experiment
lands in a falsification ledger: hypothesis, method, negative controls,
outcome, linked to its claim. The co-occurrence geometry of source (1) is a
hypothesis here; the ship bar of R001.1 decides adoption, and a miss is
recorded, not hidden.

## Technical Context

- **Language/Version**: Rust (the engine's stable toolchain line); the family adds no crate while the crate split is in flight.
- **Primary Dependencies**: the workspace's own crates only — medulla-text, medulla-semantic-index, medulla-ann-codes, medulla-ann, medulla-epistemic, medulla-graph-algos. No new external dependency: no model, no training, no GPU.
- **Storage**: the existing graph and the semantic index; coordinate records, alignment records, shape measurements and ledger records are graph records. No second store.
- **Testing**: pytest bound tests per row (planned names in [test-spec.md](test-spec.md)); benchmark baselines recorded in `crates/medulla-plan/benches/thresholds.json` under the `statgeom` keys the rows name.
- **Target Platform**: single-node engine; CPU-only, offline, deterministic.
- **Project Type**: a library-plus-server extension of the existing crates; additive modules only.
- **Performance Goals**: every row names its budgets; the binding goals are the build budget (30 s p99 on the 5000-document fixture), the extension budget (50 ms p99 per document) and the ledger write budget (10 ms p99).
- **Constraints**: specs only in this lane — no code, no benchmark run, no feature enabled. Cargo is not run on the authoring host. The engine runs no text model of its own (MEDULLA-DECISION-ENGINE-R614).
- **Scale/Scope**: the 5000-document fixture, 1000-document insert batches and 1000-pair anchor sets the budgets name.

## Constitution Check

- R-I (native Rust, crate limits): every module lands inside an existing crate; the family adds no crate.
- R-II (deadlines): every served path names its budget and refusal; no row waits on an unbounded call.
- R-III (budgets and benchmark per row): every row carries `Budget:` and `Benchmark:` clauses naming a `thresholds.json` key.
- Honesty: the co-occurrence geometry of source (1) is a hypothesis; the ship bar decides adoption; source (2) contributes no number.

## Project Structure

This change is specs-only. The planned code surface the rows name:

- `crates/medulla-semantic-index/src/statistical_geometry.rs` (planned: does not exist yet) — the co-occurrence builder and the extension kernel.
- `crates/medulla-semantic-index/src/geometry_shapes.rs` (planned: does not exist yet) — the shape sweep.
- `crates/medulla-ann-codes/src/procrustes.rs` (planned: does not exist yet) — the orthogonal fit.
- `crates/medulla-epistemic/src/evidence.rs` — the new `FalsificationRecord` type added to the existing file.
- `crates/medulla-plan/benches/thresholds.json` — the new `statgeom` keys, added by the implementation lanes.
- `tests/retrieval/test_statgeom_cooccurrence.py`, `tests/retrieval/test_statgeom_insertion.py`, `tests/retrieval/test_statgeom_alignment.py`, `tests/retrieval/test_statgeom_shapes.py`, `tests/retrieval/test_statgeom_ledger.py` (planned: do not exist yet) — the bound tests.

## Phase 0: Research

The unknowns and their resolutions are in [research.md](research.md).

## Phase 1: Design

- **Owner.** medulla; the family owns the statistical-geometry modality, the insertion kernel, the alignment registration, the shape sweep and the ledger record type.
- **Cohesion.** One capability: the geometry of the served text is measured, extended, aligned, checked and falsified in one place.
- **Dependency direction.** The new modules sit above medulla-text and beside the semantic index; nothing in the engine depends on them until a row lands.
- **Interface depth.** New abstractions: the builder, the extension kernel, the alignment registration and the shape sweep. Call sites named by file: `crates/medulla-semantic-index/src/semantic_ann_mutation.rs:59`, `crates/medulla-ann-codes/src/semantic_ann_codes/promotion.rs`, `crates/medulla-handler-retrieve/src/semantic_index/worker.rs`.
- **Special cases.** Tiny corpora refuse; a nondeterministic build refuses; an insert during a build waits for the build; a dimension mismatch refuses; a shape the checker does not implement refuses.
- **State.** Coordinates, alignment records, shape measurements and ledger records live in the graph and the semantic index; no new runtime state and no background daemon.
- **Environment.** No new environment variable: the modality flag and the thresholds keys ride the existing knob and benchmark config (`crates/medulla-server-api/src/knob_config.rs:175`).

## Phase 2: Task approach

Tasks follow the rows, producer first. The builder and its benchmark land
before the extension kernel; the alignment and the shape sweep are independent
of both; the ledger record type lands last, because it records the others.

## Complexity Tracking

none

## Build contract

- Spec gates on every commit that touches this suite: the pipelines `spec` hook (spec-standard, plan-conformance, contract-coverage) with `PIPELINES_SPEC_ID_INDEX` set, run through the wave wrapper.
- Bound tests for the landed rows (static tier — no engine build): the planned pytest files of [test-spec.md](test-spec.md), run with at most two workers.
- Benchmark baselines: `scripts/bench_gate.py` records the `statgeom` keys on first run; a row ships only with its baseline recorded.

## Production caller chain

The served ingest commit reaches `SemanticStore::add_embedding`
(`crates/medulla-semantic-index/src/semantic_ann_mutation.rs:59`); the planned
builder extends that surface, and the served quality path at `evaluate_promotion`
(`crates/medulla-ann-codes/src/semantic_ann_codes/promotion.rs`) invokes the
shape sweep. The effect boundary is the semantic index and the graph; no served
method outside the existing retrieval family is added.

### Withdrawn verification evidence

- `MEDULLA-STATISTICAL-GEOMETRY-R001`: The row was named by a commit that filed or progressed it without landing the proof its tests name; acceptance stays open until those planned tests are written and bound.

### Amendments 2026-12-18 (3.3.7 hardening)

- Raw co-occurrence counts weight the graph, not pointwise mutual information. Rejected: PPMI weights, because the path fixture then has no closed-form eigenvectors and the numeric tolerance of the row could not be stated; the ship bar decides whether a later weighting change is worth a new row.
- The row owns a small tokenizer (lower-cased Unicode alphanumeric runs of 2 or more characters) instead of reusing `TextIndex`, which exposes no term list and holds a search writer.
- The runtime extension bound of R001.2 is the coverage error (share of the document's other new terms with no known neighbour), a quantity computable at insert time. Rejected: relative L2 against a full recompute at insert time, which would need the rebuild the row exists to avoid; that comparison remains the offline check on the 5000-document fixture.
- Terms in components other than the largest get no coordinate, because several components make the leading eigenvalue repeat and the coordinates undefined.
- R001.3 allows reflections (orthogonal, determinant either sign); rejected: rotations only, which cannot align two embedders that differ by a mirror.
- R001.4 defines the bar per shape in the ontology annotation, as decided in D-6; the cyclic statistic is the modulus of the mean phase residual, chosen because it is 1 for a perfect circle and invariant to rotation and reflection.
- R001.5 keeps the outcome out of the record id (decision D-7), so the first write of a given experiment wins.

## Cross-repo seams

none
