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

- `:Observation` (core-foundation, "Something perceived by the agent",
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
renderers consume the served envelope. Row R003 follows the same split;
the arbora seam row is filed in the arbora repo when the operation lands.
