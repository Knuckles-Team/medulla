# MEDULLA-GEOSPATIAL research

Governing spec: [spec.md](spec.md). Questions asked before writing the
vocabulary, and the evidence found in the repository at the revision this
spec lands on.

## 1. What already owns space?

- **The city space**: `worldview-v1.ttl` (spec `world-view-ontology`,
  rows MEDULLA-WORLD-VIEW-R001..R004) declares `District`, `Building`,
  `Room`, `Street`, `CityPresence` with local x/z coordinates
  (`:positionX`, `:positionZ`, `:worldX`, `:worldY`), extents, overrides
  and presence state. It is the ecosystem's own layout space — Earth space
  is not its domain.
- **The geopolitical space**: `:Region` and `:Country` are owned outside
  this module (environment-v1 wires to them).
- **Places**: core-foundation declares `:Place` ("A physical, virtual, or
  contextual location", `bfo:0000004`, seeAlso `schema:Place`) and
  `:occurredAt` (Event → Place). Real-world place subtypes (`Airport`,
  `Corridor`, `Airspace`) extend `:Place`.
- Conclusion: Earth space (WGS84) has no owner; the motion record (fix,
  track, propagation) has no owner; the geospatial event subtypes have no
  owner. This module owns exactly those.

## 2. What can be reused?

- `:Observation` (core-foundation, "A value or state observed or measured at a time by a person, a device, a service or an agent",
  subtype of `:Event`) — `:Fix` extends it; SOSA close-match.
- `:Event` (core-foundation, `bfo:0000015`, equivalent to `schema:Event`) —
  the four event classes extend it.
- `:observedAt` (infrastructure-v1, range `xsd:dateTime`, no domain) —
  reused on fixes without re-declaration.
- `:TemporalFact` (core-foundation) — the bi-temporal pattern predictions
  are recorded under.
- `:sourceRef` (documentation-v1), `:confidence` (trm-v1), `:createdBy`
  (core-foundation), the evidence spine (Artifact/Fragment) — provenance
  and confidence reuse the existing spine.
- `:WeatherEvent`, `:WeatherSystem` (environment-v1) — weather stays there;
  the module's `CycloneAdvisoryEvent` records the advisory, not the system.

## 3. What does the gate enforce?

`tests/test_core_ontology_closed.py` (MEDULLA-TYPED-PACKS-R105.10.1–3):

1. Every class declared by a packaged core module reaches `bfo:0000001`
   through `rdfs:subClassOf` edges whose parents are themselves declared
   classes. The BFO chain is declared in core-foundation
   (`bfo:0000002`/`0000003` → `bfo:0000001`; `bfo:0000004` → `0000002`;
   `bfo:0000031` → `0000002`; `bfo:0000015` → `0000003`).
2. Each class has exactly one declaring module.
3. No local name names two classes across the core namespaces.

The module was designed against these rules: parents chosen from declared
BFO/core classes, all twenty class names verified free, every class in one
home (this module).

## 4. Which names are free?

A scan of every planned class and property name against all packaged modules
found `Route` (software-v1) and `Position` (finance-v1) already taken — both
avoided (`Corridor` instead of `Route`; coordinates named `geoLatitude`
instead). `estimateKind` was verified unused before declaration. All other
names (`Aircraft`, `Vessel`, `SpaceObject`, `GroundStation`, `Camera`,
`Datacenter`, `Dam`, `SubmarineCable`, `Airport`, `Airspace`, `Fix`, `Track`,
`Prediction`, `ForecastCone`, `CoverageVolume`, the event classes, the
motion properties) are free.

## 5. How do connectors map onto the vocabulary?

The world-reference-mcp connector (the ecosystem's reference pattern) maps
17 declared streams onto medulla-owned world-model classes through
`ontology_class` hints resolved at runtime, and its own ontology declares
only its lifecycle bookkeeping — never a second copy of a domain class. The
geospatial connectors follow the same pattern against this module; the seam
contract is in [contracts/connector-geospatial-mapping.md](contracts/connector-geospatial-mapping.md).

## 6. Where does the served query live?

The world-view spec established the pattern: the engine owns the query
method, arbora owns the served operation (ARBORA-FLEET-R084), and the
renderers consume the served envelope. No row of this spec specifies the
query method yet; see "Open questions".

## Open questions

Three candidate rows named no served method, no refusal codes and no knob,
so they are not specified. Each needs these answers before a row is filed.

- Q-1 (spatial query): which `Method` variant serves bounding-box,
  proximity, track and rollup reads; which refusal codes cover an unknown
  layer and an out-of-window read; which spatial index (cell grid) the
  ingest path builds; which latency and memory budget and benchmark apply.
- Q-2 (entity resolution): which pass resolves a source-named
  `registeredMark`, where it attaches on the ingest path, and which refusal
  code names a mark conflict with both claims.
- Q-3 (retention): where the per-connector window fact lives, its starting
  value, which ingest step drops raw fixes, and which mutation writes the
  derived aggregates that outlive the window.

## Grounding

- Entry point: `crates/medulla-core/ontology/catalog-v1.ttl:11` imports the
  geospatial module.
- Caller: `medulla/ontology/__init__.py:40` (`read`) resolves the module
  file for the bound tests and connector certification.
- Data store: `crates/medulla-core/ontology/geospatial-v1.shapes.ttl:72`
  holds the coverage-volume `estimateKind` shape.
- Contract: `contracts/connector-geospatial-mapping.md:1`.
- Gate: `tests/test_core_ontology_closed.py:100` and `:152`.
- Refusal code: `crates/medulla-method-contract/src/contract/server_error_code.rs:1` (the closed enum of codes; `FORMAL_CHECK_FAILED` is declared at `crates/medulla-prover/src/proof_check.rs` per MEDULLA-FORMAL-VERIFICATION)
  (`SHACL_VIOLATION`).
- Guard: `crates/medulla-server-batch-compile/src/icv_guard.rs:273` (`CoreIcvGuard::check_graph`) and `:914` (`compiled_policy`).
- Existing rows: `MEDULLA-GEOSPATIAL-R001`, `MEDULLA-GEOSPATIAL-R002`,
  `MEDULLA-WORLD-VIEW-R001`.
- Cross-repo row: `ARBORA-FLEET-R084` (the served-read pattern).

## Assumptions

- A-1: Core-foundation already names `:Place`, `:Event` and `:Observation`. Status: resolved-by-fact `tests/test_core_ontology_closed.py:100`. Decision: extend them; declare no parallel class.
- A-2: Shape failures surface as one typed refusal on the RDF write methods. Status: resolved-by-fact `crates/medulla-handler-sparql/src/rdf/triples.rs:87`. Decision: `MEDULLA-GEOSPATIAL-R002` refuses `SHACL_VIOLATION` on `AddTriples`, `RemoveTriples` and `DropNamedGraph`, where the write guard's rejection is prefixed with the code (`triples.rs:87`, `:165`, `:212`; routed in `crates/medulla-capabilities/src/error_routing.rs:3103`); the code is registered at `crates/medulla-method-contract/src/contract/server_error_code.rs:937`.

## Gap sweep

- crud: n/a: the rows add vocabulary and shapes, not stored records
- consumers: MEDULLA-GEOSPATIAL-R001
- config: n/a: the rows add no knob
- docs: n/a: the spec, plan and quickstart document the module
- observability: n/a: the module adds no runtime path to observe
- security-privacy: MEDULLA-GEOSPATIAL-R001
- performance: n/a: the module loads once at bootstrap
- deploy: n/a: the module ships in the existing ontology packaging
- non-goals: n/a: the spatial query, resolution and retention questions are open, and rendering belongs to the front ends

## Contradictions

- same-repo: none found; worldview-v1 and environment-v1 keep their classes
- cross-repo-index: none found; no row of another repository declares a geospatial class or shape
- constitution: none found
- ecosystem-boundaries: none found; medulla owns the vocabulary, arbora the served operation

## Decisions

- D-1: R002 refuses `SHACL_VIOLATION` on the three RDF write methods, and the guard's text names the violated shape; a route that runs the guard outside those methods is not covered by this row's code.

## Alternatives

- A second city module. Rejected: worldview-v1 owns city space.
- Vehicles inside environment-v1. Rejected: weather and motion change for different reasons.
- Keeping the three engine rows as planned placeholders. Rejected: a row must be fully specified or not exist.

## Review

- Author: the spec hygiene authoring agent
- Reviewer: spec-readiness reviewer agent GEO-R
- R-1: R002 said it refuses nothing typed, but the RDF write methods prefix the guard's rejection with `SHACL_VIOLATION`. Closed by: MEDULLA-GEOSPATIAL-R002
- R-2: R002 said the shapes bind a tracked asset, but only four classes are targeted. Closed by: MEDULLA-GEOSPATIAL-R002
- R-3: test-spec called an empty track valid, while the track shape requires one fix. Closed by: MEDULLA-GEOSPATIAL-R002
- R-4: The guard runs only when the integrity mode is not none, so the trigger now says so. Closed by: decided D-1
- R-5: R001 classes, properties, parents and the WGS84 and SOSA mappings match the module file for all 20 classes. Closed by: MEDULLA-GEOSPATIAL-R001
