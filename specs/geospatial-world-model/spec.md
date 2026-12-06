# MEDULLA-GEOSPATIAL — Geospatial world model: the real-world ontology rollup

Owner: Medulla. Cross-repo IDs (planned seams): ARBORA world-query operations
(family to be filed in the arbora repo), SCION live-feed source adapter
(family to be filed in the scion-sdk repo), CONN-SEISMIC-EVENTS,
CONN-FLIGHT-SOURCES, CONN-WORLD-REFERENCE-MCP-GEODATA.
Public provenance: spec-first change; files the real-world geospatial
vocabulary that the ecosystem's world queries and geospatial connectors roll
up onto, per the surpass plan whose decisions (D1–D5) were locked 2026-12-06.

## Delivery mapping

Component: the core ontology modules shipped by the engine, and (later rows)
the engine's spatial query surface.

Depends-on: the shared ontology base and core-foundation vocabulary
(:Place, :Event, :Observation, :occurredAt, :observedAt, :TemporalFact,
:sourceRef, :confidence); environment-v1 (:WeatherSystem, :WeatherEvent)
and worldview-v1 (MEDULLA-WORLD-VIEW city space) stay single-authority and
are referenced, never re-declared.
Extends: the catalog (`catalog-v1.ttl`) loads the new module beside the
existing vocabulary modules.
References: the connector-surface standard (every connector ontology class
reaches a core class through `rdfs:subClassOf`); the world-reference-mcp
`ontology_class` mapping pattern.
Code: none in this row set — vocabulary registration is data, not a new
crate; rows R003–R005 name engine code when they land.

## User Scenarios & Testing

### User Story 1 - Connectors roll up onto one vocabulary (Priority: P1)

As a connector maintainer ingesting a public geospatial feed (flights,
vessels, satellites, quakes, fires, weather, cameras, launches), I need one
core vocabulary that every geospatial source maps onto, so that facts from
independent feeds describe the same world without each connector inventing
its own classes.

**Acceptance Scenarios**:

1. **Given** the geospatial module is registered under the shared ontology
   base, **When** the ontology is loaded, **Then** the asset classes
   (`Aircraft`, `Vessel`, `SpaceObject`, `GroundStation`, `Camera`,
   `Airport`, `Corridor`, `Airspace`, `Datacenter`, `Dam`, `SubmarineCable`),
   the motion record (`Fix`, `Track`, `Prediction`, `ForecastCone`,
   `CoverageVolume`) and the event classes (`EarthquakeEvent`,
   `WildfireEvent`, `SpaceLaunchEvent`, `CycloneAdvisoryEvent`) exist, each
   placed under a core or BFO parent, and the catalog loads the module.
2. **Given** the loaded ontology, **When** the core-closed gate runs, **Then**
   every class the module declares reaches `bfo:0000001` through core
   classes, each class has exactly one declaring module, and no local name
   names two core classes — so a pack class extending any geospatial class
   rolls up to the one root.
3. **Given** the city space (worldview-v1) and weather (environment-v1),
   **When** the geospatial module is loaded, **Then** neither is re-declared:
   `District`, `Building`, `Room`, `Street`, `CityPresence`, `WeatherEvent`
   and `WeatherSystem` keep their single declaring modules.

### User Story 2 - Facts carry their honesty (Priority: P1)

As an analyst or an agent reading world facts, I need every fact to say how
it was held — observed, estimated or derived — so that a coarse-estimate
source is never mistaken for a measurement, and the served picture never
silently upgrades an estimate.

**Acceptance Scenarios**:

1. **Given** the geospatial shapes are loaded, **When** a fix is validated,
   **Then** it must carry WGS84 latitude, longitude and the `observedAt`
   time its source reports.
2. **Given** a coverage volume or any estimated geometry, **When** it is
   validated, **Then** its `estimateKind` is one of `observed`, `estimated`
   or `derived`, and a coverage volume names the camera it estimates.
3. **Given** a tracked asset, **When** it is validated, **Then** it carries
   at most one registration mark per source and at most one operator, and
   the operator is an organization — never a natural person.

### User Story 3 - One spatial query over stored facts (Priority: P2)

As an agent or a surface (browser, terminal, desktop, city embed), I need
one spatial query method over the stored world facts — bounding box,
proximity, track and the active-layer rollup — so that every surface reads
the same world through the same door instead of fusing feeds per session.

**Acceptance Scenarios** (planned; the row lands with the engine work):

1. **Given** stored fixes, tracks and events, **When** the spatial query
   method is called with a bounding box or a proximity request, **Then** it
   answers from stored facts in a stable envelope with typed refusals, and
   the read performs no write.
2. **Given** an as-of time, **When** the timeline query is called, **Then**
   the answer replays the world at that time from the bi-temporal record.

### User Story 4 - One asset, many sources (Priority: P2)

As the world model, I need the same aircraft, vessel or satellite reported
by two or more public feeds to resolve to one asset identity, with each
source kept as evidence, so that cross-source facts join without a second
registry.

**Acceptance Scenarios** (planned; the row lands with the engine work):

1. **Given** fixes for the same registration mark from two feeds, **When**
   entity resolution runs, **Then** one asset identity holds both as
   per-source evidence, and a conflicting mark refuses rather than merges.

### User Story 5 - Volume stays governed (Priority: P3)

As an operator of high-cadence feeds, I need raw fixes kept in a governed
window and derived aggregates (tracks, density, counts) kept durably, so
that live volume cannot grow the store without limit and the durable layer
is the derived knowledge, not every raw fix.

**Acceptance Scenarios** (planned; the row lands with the engine work):

1. **Given** a feed whose window fact is set, **When** the window rolls,
   **Then** raw fixes outside the window are dropped while their derived
   aggregates remain, and the window size is a governed fact, never a code
   constant.

### Edge Cases

- A feed with zero fixes in a window derives an empty track, not an error.
- A fix whose source reports no course or speed is valid; those are optional.
- An estimated geometry served without `estimateKind` is refused by shape.
- A class name that collides with an existing core local name is refused by
  the core-closed gate at load time.
- A request that names a natural person as a tracked subject is out of scope:
  the module declares no class or property whose domain or range is `:Person`.

## Requirements

- **FR-001**: the geospatial vocabulary is one module under the shared
  ontology base — asset classes, the WGS84 motion record and the
  geospatial event classes, placed under core and BFO parents, mapped to
  WGS84 and SOSA, registered in the catalog, passing the core-closed gate;
  it adds no parallel city, weather or organism model and never tracks a
  natural person. Rows: `MEDULLA-GEOSPATIAL-R001`.
- **FR-002**: SHACL shapes make the record structural — a fix carries its
  coordinates and time, a track holds fixes, a prediction names its
  subject, a coverage volume names its camera, and `estimateKind` takes
  exactly `observed`, `estimated` or `derived`. Rows: `MEDULLA-GEOSPATIAL-R002`.
- **FR-003**: one spatial query method answers bounding-box, proximity,
  track and active-layer rollup reads from stored facts in a stable
  envelope with typed refusals; a read never writes; the timeline replays
  from the bi-temporal record. Rows: `MEDULLA-GEOSPATIAL-R003`.
- **FR-004**: entity resolution gives one asset identity per real-world
  asset across sources, with per-source evidence; conflicts refuse, never
  merge silently. Rows: `MEDULLA-GEOSPATIAL-R004`.
- **FR-005**: raw-fix retention is a governed per-connector window fact;
  derived aggregates outlive the window; window changes are facts with a
  stated reason. Rows: `MEDULLA-GEOSPATIAL-R005`.

## Success Criteria

- **SC-001**: the bound vocabulary and shapes tests pass and the
  core-closed ontology gate stays green with the module loaded. Rows:
  `MEDULLA-GEOSPATIAL-R001`, `MEDULLA-GEOSPATIAL-R002`.
- **SC-002** (planned): the served spatial query answers a seeded world
  within the engine's typed-query budget, and every refusal is typed. Rows:
  `MEDULLA-GEOSPATIAL-R003`.
- **SC-003** (planned): two feeds for one asset resolve to one identity in
  the resolution test, and a mark conflict refuses. Rows:
  `MEDULLA-GEOSPATIAL-R004`.
- **SC-004** (planned): after a window roll, only derived aggregates remain
  for the dropped interval, provable from stored facts. Rows:
  `MEDULLA-GEOSPATIAL-R005`.

## Assumptions

- The core-foundation vocabulary already names `:Place`, `:Event`,
  `:Observation`, `:occurredAt`, `:observedAt`, `:TemporalFact`,
  `:sourceRef` and `:confidence`; the geospatial module uses them and adds
  only what no module names.
- Weather systems and observations stay in environment-v1; the city space
  stays in worldview-v1 (MEDULLA-WORLD-VIEW); organisms and their
  observations stay in life-v1 and nutrition-v1.
- The served world-query operation is arbora's seam over this module's
  read path (the ARBORA-FLEET-R084 pattern); the globe renderers are
  arbora-city's and overstory's seams over the served envelope.
- Domain maths (propagation, viewshed geometry, distance) stay native in
  the engine when their rows land; connectors never own domain maths.

## Why a new spec

Searched the existing specs: `world-view-ontology` owns the ecosystem's own
city space (District, Building, Room, Street, CityPresence — x/z local
coordinates, MEDULLA-WORLD-VIEW rows); the vocabulary specs (orchestration,
data-platform, supply-chain, media-and-personal) own their domains;
environment-v1 owns weather; none defines real-world geospatial classes, a
WGS84 motion record, or the rollup target geospatial connectors map onto.
No existing spec owns this capability; this spec is the owner. The
world-reference connector spec was read: it establishes the `ontology_class`
mapping pattern this module's classes are designed to receive.

## Scope and interfaces

Owned: the geospatial vocabulary module and its shapes, the catalog
registration, and (when their rows land) the spatial query method, entity
resolution and retention policy in the engine. Cited, not re-specified: the
core-closed gate (MEDULLA-TYPED-PACKS-R105.10.x), the city space
(MEDULLA-WORLD-VIEW-R001..R003), weather (environment-v1), the served
layout-read pattern (ARBORA-FLEET-R084), the connector-surface standard
(pipelines). Non-goals: rendering, served operations and admission (arbora),
the globe UIs (overstory, arbora-city, tuig, axil), feed fetching
(connectors), person tracking (out of scope by design).

## Traceability

| Label | Rows | Design section | Test ID | Evidence |
|---|---|---|---|---|
| FR-001 | `MEDULLA-GEOSPATIAL-R001` | plan.md Phase 1: Design | `tests/test_geospatial_ontology.py` (7 tests) | bound |
| FR-002 | `MEDULLA-GEOSPATIAL-R002` | plan.md Phase 1: Design | `tests/test_geospatial_shapes.py` (3 tests) | bound |
| FR-003 | `MEDULLA-GEOSPATIAL-R003` | plan.md Phase 2: Design | `tests/test_geospatial_served.py` (planned) | PENDING |
| FR-004 | `MEDULLA-GEOSPATIAL-R004` | plan.md Phase 2: Design | `tests/test_geospatial_resolution.py` (planned) | PENDING |
| FR-005 | `MEDULLA-GEOSPATIAL-R005` | plan.md Phase 2: Design | `tests/test_geospatial_retention.py` (planned) | PENDING |
