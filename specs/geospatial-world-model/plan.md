# MEDULLA-GEOSPATIAL — Implementation plan

Governing spec: [spec.md](spec.md). Rows: [requirements.md](requirements.md).

## Summary

The geospatial world model is a thin extension of the core ontology: one
module (`geospatial-v1.ttl`) declaring the real-world vocabulary every
geospatial connector rolls up onto — assets of movement and observation,
places of movement, the WGS84 fix/track/prediction record, and the seismic,
wildfire, launch and storm-advisory events — with SHACL shapes that make the
observed-vs-estimated honesty rule structural, and the catalog registration
that loads it. Rows R003–R005 (the spatial query method, entity resolution
and the retention policy) are engine work that lands after the vocabulary,
each with its bound test. The served world-query operation, the live-feed
adapter convention and the connector repos are cross-repo seams cited here,
specified in their owning repos.

## Technical Context

- **Language/Version**: Turtle data for the vocabulary and shapes (rows
  R001–R002), registered through the existing ontology packaging; the engine
  rows R003–R005 are native Rust with the engine's Python test surface.
- **Primary Dependencies**: core-foundation (`:Place`, `:Event`,
  `:Observation`, `:occurredAt`, `:observedAt`, `:TemporalFact`), the BFO
  classes declared in core-foundation, WGS84 (wgs84_pos) and SOSA mappings
  as skos annotations. No new crates for R001–R002.
- **Storage**: the vocabulary ships in the wheel through the existing
  ontology injection; the engine rows store facts through the existing
  mutation path — no second store.
- **Testing**: Python bound tests through the engine's Python test surface
  (`pytest`, `no_engine` for the vocabulary rows); the planned engine tests
  are named in [test-spec.md](test-spec.md).
- **Target Platform**: the native Rust engine, single-node build; Linux.
- **Project Type**: library/engine.
- **Performance Goals**: R003 names its latency and memory budgets and a
  benchmark when it lands (the medulla row rule); R001–R002 are data.
- **Constraints**: no parallel model — city space (worldview-v1), weather
  (environment-v1) and organisms (life-v1) keep single authority; no person
  tracking; vocabulary registration is data; a read never writes.
- **Scale/Scope**: the vocabulary is bounded by this document; connector
  volume is governed by R005's window facts when that row lands.

## Constitution Check

- Single owner: pass — Medulla owns the vocabulary, the facts and the query;
  served operations (arbora), feed fetching (connectors) and rendering
  (overstory, arbora-city, tuig, axil) belong to their owners.
- No parallel model: pass — the module extends the core under the shared
  ontology base and points at the classes core already names; the
  no-parallel test proves city and weather stay single-authority.
- Reuse before adding: pass — `:Place`, `:Event`, `:Observation`,
  `:occurredAt`, `:observedAt`, `:TemporalFact`, `:sourceRef` and the
  evidence spine are reused; the module adds only what no module names.
- Evidence over claims: pass — R001 and R002 bind real tests in
  `tests/test_geospatial_ontology.py`; R003–R005 name their planned tests
  and stay PENDING until they land.

## Project Structure

- `crates/medulla-core/ontology/geospatial-v1.ttl` — the vocabulary module.
- `crates/medulla-core/ontology/geospatial-v1.shapes.ttl` — the ABox shapes.
- `crates/medulla-core/ontology/catalog-v1.ttl` — the catalog import.
- `tests/test_geospatial_ontology.py` — the bound tests (R001, R002).
- `specs/geospatial-world-model/` — this spec suite, with the connector
  mapping contract in `contracts/`.

## Phase 0: Research

- What already owns space? The city space (worldview-v1, MEDULLA-WORLD-VIEW:
  x/z local coordinates for the ecosystem's own layout) and the geopolitical
  `:Region`/`:Country`; neither owns Earth space. See [research.md](research.md).
- What can be reused? core-foundation's `:Place`, `:Event`, `:Observation`,
  `:occurredAt`, `:observedAt`, `:TemporalFact`; the evidence spine
  (`:sourceRef`, artifacts); `:confidence`. The motion record is genuinely
  new: no module names a position fix, a track or a propagation.
- What does the gate enforce? The core-closed gate
  (`tests/test_core_ontology_closed.py`): every class reaches `bfo:0000001`
  through declared-core parents, one home per class, no repeated local name.
  The module was designed against it before writing.
- Which names are free? A collision scan of every planned class and property
  name across all packaged modules found `Route` (software-v1) and `Position`
  (finance-v1) taken; every name this module uses is free.

## Phase 1: Design

- **Owner**: one module, one shapes file, one catalog line.
- **Cohesion**: the real-world geospatial domain in one module: assets,
  places, motion record, events, coordinates and the honesty flag.
- **Dependency direction**: the module depends on core (parents, shared
  properties); connectors and the engine's query rows depend on this module;
  nothing in the engine depends back on the vocabulary.
- **Interface depth**: the module's public surface is its class and property
  IRIs plus the shapes; connectors reach it through `ontology_class` hints
  ([contracts/connector-geospatial-mapping.md](contracts/connector-geospatial-mapping.md)).
- **Special cases**: an empty track (zero fixes in a window) derives empty,
  not an error; a fix without course or speed is valid, both optional; an
  estimated geometry served without `estimateKind` is refused by shape; a
  local name colliding with a core name is refused by the core-closed gate
  at load time; a natural person is never a tracked subject — no class or
  property has `:Person` as domain, range or subclass.
- **State**: the vocabulary and shapes are immutable data with no runtime
  state, shipped in the wheel through the existing ontology packaging; the
  planned engine rows store state only through the existing mutation path —
  fixes, tracks and aggregates as facts, the retention window as a governed
  fact — never a second store.
- **Environment**: no new runtime dependency for the landed rows (Turtle
  data, existing packaging); the planned engine rows run native in the
  engine (Linux, single-node build) and are proven through the engine's
  Python test surface.
- **Alternatives rejected**: a second city module (rejected — worldview-v1
  owns city space); extending environment-v1 with vehicles (rejected —
  environment owns weather and habitats, not motion); one class per feed
  (rejected — that is the parallel model this spec exists to prevent).

### Planned engine rows (R003–R005)

- **R003 spatial query**: one method over the engine's typed-query envelope
  answering bbox, proximity, track and rollup reads; native spatial index
  (geohash or H3 cells) built at ingestion; bi-temporal replay through the
  `:TemporalFact` pattern; typed refusals; benchmark row named with the code.
- **R004 entity resolution**: source-named marks resolve within a source;
  cross-source `sameAs` only with stated evidence; conflicts refuse.
- **R005 retention**: the window fact governs raw-fix retention at ingestion;
  derived aggregates are written through the existing mutation path and
  outlive the window.
- Each row lands with its bound test from [test-spec.md](test-spec.md) and a
  `Spec:` trailer naming the row.

## Phase 2: Task approach

[tasks.md](tasks.md) is generated from the rows of
[requirements.md](requirements.md), producer first: the vocabulary (R001,
tasks T001–T003) lands before the shapes (R002, T004–T005), because the
shapes target the classes the vocabulary declares and the no-parallel and
core-closed gates judge both together. The engine rows land after, each with
its bound test from [test-spec.md](test-spec.md) and its own `Spec:`
trailer: T006 (R003), T007 (R004), then T008 (R005 — its retention policy
reads R003's query facts and depends on R001). T001–T005 are done and
verified; T006–T008 are pending. The cross-repo seam filing is not a row of
this repo and is tracked under "Cross-repo seams" below.

## Complexity Tracking

none — the Constitution Check passes on every principle; there is no
violation to carry, and no simpler alternative rejected beyond the ones
Phase 1: Design records.

## Build contract

- Spec gates on every commit that touches this suite: the pipelines `spec`
  hook (spec-standard, plan-conformance, contract-coverage) with
  `PIPELINES_SPEC_ID_INDEX` set, and `python3 scripts/check_public_specs.py`.
- Bound tests for the landed rows (static `no_engine` tier — no build, no
  server): `pytest tests/test_geospatial_ontology.py tests/test_geospatial_shapes.py -v`.
- Core-closed ontology gate: `pytest tests/test_core_ontology_closed.py -v`
  stays green with the module loaded — one home per class, no repeated
  local name, every class reaches `bfo:0000001`.
- CI tiers that judge this change: `light-gates` (lint), `gates-ontology`,
  `python-suite`, and the workspace build and test jobs; Rust is never
  compiled in the spec lane — the CI jobs judge it.
- The planned engine rows (R003–R005) land with their own bound tests;
  R003 names its latency and memory budgets and a benchmark when it lands.
- No duplicate implementation: connectors never redeclare a domain class
  (the contract's rule); the engine rows write through the existing
  mutation path — no second store.

## Production caller chain

- Entry: the ontology catalog `crates/medulla-core/ontology/catalog-v1.ttl:11`
  — its `owl:imports` names the geospatial module beside the other
  vocabulary modules; the catalog and module ship in the wheel through the
  existing ontology packaging.
- Surface: `medulla/ontology/__init__.py` — `read()` (line 40),
  `shape_names()` (line 55), `catalog()` (line 61), `catalog_order()`
  (line 67) and `module_files()` (line 75) resolve the module IRI to
  `geospatial-v1.ttl`; the bound tests and the connector certification
  read through this surface.
- Shapes: `crates/medulla-core/ontology/geospatial-v1.shapes.ttl` — the
  engine's SHACL/ICV layer (`crates/medulla-shacl/`) validates
  connector-ingested records against the packaged shapes at commit time.
- Consumers: connector ingest certification resolves `ontology_class` hints
  against the packaged ontology (the world-reference pattern); the served
  world-query read (planned, arbora seam) consumes the R003 method over
  these facts.
- Persistence boundary: facts are stored through the existing mutation path
  — no second store.
- Obsolete paths to delete: none — the module is additive.
- Planned rows R003–R005 name their own caller chains when they land: the
  engine's typed-query envelope (R003), the resolution pass over ingested
  fixes (R004), the ingestion-time retention policy (R005).

## Cross-repo seams

- Connector ingest maps onto the geospatial vocabulary and the served world-query read — provider medulla `MEDULLA-GEOSPATIAL-R001`, `MEDULLA-GEOSPATIAL-R002`, `MEDULLA-GEOSPATIAL-R003`; consumer arbora `ARBORA-FLEET-R084` — [contracts/connector-geospatial-mapping.md](contracts/connector-geospatial-mapping.md)

Seam filing (pending; no row of this repo yet): the consumption rows are
filed in their owning repos — scion-sdk's live-feed source adapter
convention, the seismic and flight connector repos, and the arbora
world-query operation rows (the arbora served-read pattern is
ARBORA-FLEET-R084). They are cited here, never duplicated; nothing in this
repo waits on them.
