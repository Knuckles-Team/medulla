# MEDULLA-WORLD-VIEW — Implementation plan

Governing spec: [spec.md](spec.md). Rows: [requirements.md](requirements.md).

## Summary

The world view is a spatial extension of the core ontology: four spatial
classes (`District`, `Building`, `Room`, `Street`), the spatial properties
(`hasInterior`, `position` and its sub-properties, the building extent) and
the core `locatedIn`, all declared in the existing `worldview` module. The city
layout of a tenant is a deterministic placement derived from the connector
catalog, plus explicit manual overrides with stated reasons. The engine has no
spatial method. A client read in `medulla/world_view.py` returns the layout
(stored overrides plus the derived placement computed on the read) in a stable
envelope. City presence is revisioned graph facts with one writer for a person.
The live consumers are arbora's served layout read and the arbora-city engine.

## Technical Context

- **Language/Version**: Turtle vocabulary in the native engine, and the engine's own Python client for the layout and presence functions.
- **Primary Dependencies**: the shared ontology base, the existing vocabulary modules, and the generated graph send helpers. No new crates.
- **Storage**: tenant-scoped graph nodes written through the existing mutation methods. Overrides and presence are facts, and the derived placement is not persisted.
- **Testing**: Python bound tests through the engine's Python client (`pytest`), named in [test-spec.md](test-spec.md).
- **Target Platform**: the native Rust engine, single-node build; Linux development environment.
- **Project Type**: library (the engine's Python client beside the Rust engine).
- **Performance Goals**: no budget numbers and no benchmark (D-5 in [research.md](research.md)). The override read stops at 1000 nodes and the presence read at 10000.
- **Constraints**: no new crates, no served authority, no second ontology; a read never writes.
- **Scale/Scope**: one district, at most a few hundred connectors per tenant, single-tenant reads.

## Constitution Check

- Single owner: pass. Medulla owns the vocabulary and the facts; the served operation belongs to arbora and the city engine to arbora-city.
- No parallel model: pass. The extension registers under the shared ontology base and points at existing entity classes.
- Reuse before adding: pass. The ontology gate and the existing mutation methods are reused.
- Native Rust (R-I): deviation, decided D-4. The placement and the presence guard run in the Python client.
- Budgets and benchmark (R-III): deviation, decided D-5.
- Evidence over claims: pass. Each row names a bound test.

## Project Structure

- `crates/medulla-core/ontology/worldview-v1.ttl`: the vocabulary.
- `medulla/world_view.py`: the layout, the override store, the envelope and the city state functions.
- `tests/test_world_view_ontology.py`, `tests/test_world_view_layout.py`,
  `tests/test_world_view_city_state.py`: the bound tests.

## Phase 0: Research

- Where do the spatial classes register? In the existing `worldview` module, beside the other vocabulary modules.
- What is stored and what is derived? Derived placement is computed from the connector catalog and never stored. Only overrides with a stated reason are stored, so the city cannot drift from the fleet.
- What does the consumer receive? A stable envelope for one tenant layout, built from stored overrides plus the derived placement.

See [research.md](research.md) for the questions and the evidence found.

## Phase 1: Design

- **Owner**: `worldview-v1.ttl` holds the vocabulary; `medulla/world_view.py` holds the derivation, the override store, the envelope and the city state.
- **Cohesion**: one domain (city spatial facts) in one vocabulary module and one Python module.
- **Dependency direction**: the module depends on the core ontology classes and the generated graph helpers. Consumers depend on this module. Nothing in the engine depends back on the world view.
- **Interface depth**: one vocabulary module, two pure layout functions, one override store and one envelope read. It adds one snapshot reader and one heartbeat writer. Reads never write.
- **Special cases**: an empty catalog derives an empty layout. An override for a removed connector is reported stale. A duplicate server id refuses.
- **State**: stored facts are overrides and presence nodes. The derived placement is recomputed on every read.
- **Environment**: the tests use an in-memory fake client that records every request.

## Phase 2: Task approach

- R001 first (vocabulary), then R002 (derivation and override store), then R003 (the envelope read). R004 and its children (city presence) come last.

## Complexity Tracking

New surface is one vocabulary module and one Python module. No benchmark row exists yet (D-5).

## Build contract

The vocabulary registers without a schema migration (ontology extension). The override store and the heartbeat writer commit through existing mutation methods. CI runs the bound tests.

## Production caller chain

Arbora's served layout read (ARBORA-FLEET-R084) builds the layout for the arbora-city engine. Until the pinned engine release carries `medulla.world_view`, arbora keeps a local copy of the placement rule (D-3). Arbora's presence operations call `CityStateReader.snapshot` and `CityStateWriter.heartbeat`.

## Cross-repo seams

- [ARBORA-FLEET-R084](https://github.com/Knuckles-Team/arbora/blob/main/specs/fleet-catalog-and-tools/requirements.md): arbora serves the city layout read from these spatial facts (provider: this spec R003; consumer: arbora).
- CITY-WORLD-R021 in arbora-city: the Medulla-backed world layout consumes this vocabulary and layout. Consumer: arbora-city. Provider: this spec, R001 to R003.

### Amendments

2026-11-16: Initial plan with a vocabulary extension, derived placement and stored overrides.
2026-12-10: The engine has no spatial method; the envelope is a client read (D-1). The city view moved to arbora-city (D-2).
2026-12-18: `MEDULLA-WORLD-VIEW-R005` is retired in favour of `MEDULLA-CQ-XSRC-R013`, which already owns the landed `link-keys` module; the rejected alternative was to keep both rows and split the module, which would give one file two owners. `MEDULLA-WORLD-VIEW-R006` appends its terms to the module of `MEDULLA-ROBOTICS-MODALITIES-R007` instead of creating a second `robotics-v1.ttl`; the rejected alternative was a separate module, which would collide on the file name. `MEDULLA-WORLD-VIEW-R007` is a new non-optional module `land-development` with Place, Document, Event and Observation parents; the rejected alternative was `:Feature` and `:Region` parents, which are a code-symbol cluster and a geopolitical entity. Authority rows are tenant data and ship only as a test fixture; the rejected alternative was to ship rows in the default schema, which would name connection endpoints the engine does not own.
