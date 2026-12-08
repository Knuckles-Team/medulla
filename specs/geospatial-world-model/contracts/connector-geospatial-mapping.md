# Contract — Connector mapping onto the geospatial vocabulary

Provider: medulla MEDULLA-GEOSPATIAL-R001
Provider: medulla MEDULLA-GEOSPATIAL-R002
Provider: medulla MEDULLA-GEOSPATIAL-R003
Consumer: arbora ARBORA-FLEET-R084

The provider side is medulla: the vocabulary module (R001), the shapes (R002)
and the spatial query method (R003, planned) that served reads consume. The
consumer side named here is arbora's served read: ARBORA-FLEET-R084 (the
`fleet.city.layout` read) is the served-read pattern — a READ effect, a typed
envelope, the consumer stores nothing, `UNAVAILABLE` when its port is
unbound — that the future world-query operation family follows over the R003
method. The geospatial connector repos (seismic, flight, and the future
maritime, orbital, weather, fire, air-quality, camera, imagery, news, transit
and static-infra repos) and scion-sdk's live-feed source adapter convention
consume the mapping rule below; their consumption rows are filed in their
own repos.

## Wire shape

A connector declares each ingest stream's target class through its
`ontology_class` hint, resolved at certification time against the packaged
core ontology; the hint names a class this contract's provider side declares
(the geospatial module — or environment/life/nutrition for the weather,
wildlife and observations those modules own). The connector's own ontology
file declares only its lifecycle bookkeeping (sync runs, fetch budgets) —
never a second copy of a domain class. A mapped stream lands as facts typed
by the provider classes: a position report is a `:Fix` carrying
`:geoLatitude`, `:geoLongitude` and `:observedAt` (plus `:courseOverGround`
and `:speedOverGround` when the source carries them); consecutive fixes of
one asset join its `:Track` through `:hasFix` in `:fixSequence` order; an
asset is one of `:Aircraft`, `:Vessel`, `:SpaceObject`, `:GroundStation` or
`:Camera` with its source-named `:registeredMark` and `:operatedBy`; an
event is its event class with `:occurredAt` a `:Place`. The shapes (R002)
validate every ingested record at commit time; served reads consume the R003
method over these facts in a typed envelope — read-only, the consumer stores
nothing (the R084 served-read pattern).

## Refusal codes

- A stream whose `ontology_class` hint names a class no module declares →
  certification refuses, naming the hint.
- A stream that re-declares a domain class in its own ontology → the
  connector gate refuses (duplicate authority).
- An estimated geometry served without `estimateKind` → SHACL refuses.
- A window fact absent for a high-cadence feed → the feed is admitted with
  the engine's default window until an operator states one (R005).
- A served read whose port is unbound refuses `UNAVAILABLE` (the R084
  served-read pattern).

## Authoritative types

- medulla `geospatial-v1.ttl` (R001): the geospatial classes and properties
  — the single declaring module for them.
- medulla `geospatial-v1.shapes.ttl` (R002): the ABox shapes and the
  `estimateKind` flag's three kinds (`observed`, `estimated`, `derived`).
- core-foundation: `:Place`, `:Event`, `:Observation`, `:occurredAt`,
  `:observedAt`, `:TemporalFact`, `:sourceRef`, `:confidence` — reused,
  never redeclared.
- worldview-v1: city space (`District`, `Building`, `Room`, `Street`,
  `CityPresence`) — single authority, cited never redeclared.
- environment-v1: weather (`WeatherEvent`, `WeatherSystem`); life-v1:
  organisms — single authorities, cited never redeclared.
- Connector repos: lifecycle bookkeeping only (sync runs, fetch budgets) —
  never a domain class.
- arbora: served operations and their envelopes (the R084 pattern) — stores
  nothing.
- scion-sdk: the live-feed source adapter convention (bounded sweeps,
  durable receipts, credit governors as governed facts).

## Test vectors

- `tests/test_geospatial_ontology.py::test_module_is_registered_in_the_catalog`
  and the six sibling bound tests named in [../test-spec.md](../test-spec.md)
  — the module ships in the catalog and module map, every class carries a
  label and comment, the core hierarchy holds, WGS84 and SOSA mappings hold,
  property domains and ranges hold, no parallel city or weather model, and
  no `:Person` type.
- `tests/test_geospatial_shapes.py::test_shapes_target_the_geospatial_classes`
  and the two sibling bound tests — the six record classes are targeted, the
  fix shape requires exactly its coordinates and time, and `estimateKind` is
  shape-checked with exactly its three kinds.
- Planned engine vectors (R003–R005), named in
  [../test-spec.md](../test-spec.md): the served spatial query, entity
  resolution and window-roll tests.
- Refusal vectors: an unknown `ontology_class` hint, a redeclared domain
  class and an estimated geometry served as observed each refuse at the
  stage the Refusal codes section names.

## The mapping rule

A connector declares each ingest stream's target class through its
`ontology_class` hint, resolved at certification time against the packaged
core ontology. The hint names a class the geospatial module (or
environment/life/nutrition for weather, wildlife and observations they own)
already declares. The connector's own ontology file declares only its
lifecycle bookkeeping (sync runs, fetch budgets) — never a second copy of a
domain class. This is the world-reference-mcp pattern, extended to the
geospatial domain.

## Required shapes of a mapped stream

1. **Positions are fixes.** A position report is a `:Fix` with
   `:geoLatitude`, `:geoLongitude`, `:observedAt` (the time the source
   reports) and, when the source carries them, `:courseOverGround` and
   `:speedOverGround`. Consecutive fixes of one asset join its `:Track`
   through `:hasFix`; track order is `:fixSequence`, never arrival order.
2. **Assets are assets.** A tracked platform is one of `:Aircraft`,
   `:Vessel`, `:SpaceObject`, `:GroundStation`; a public camera is `:Camera`.
   Its catalog mark is `:registeredMark` (source-named: tail number, MMSI,
   NORAD id); its operator is `:operatedBy` an organization.
3. **Estimates say so.** Coarse-estimate geometry (camera poses, perimeters,
   viewsheds) carries `:estimateKind` "estimated" with the method named in
   its evidence; derived geometry carries "derived"; a source measurement
   carries "observed". Relabelling an estimate as observed is a certification
   failure.
4. **Events happened at places.** A seismic, wildfire, launch or advisory
   report is its event class with `:occurredAt` a `:Place` and, when the
   source reports one, `:eventMagnitude` (the scale is a source literal).
5. **Licence and provenance ride the evidence spine.** Every ingested record
   keeps its source (`:sourceRef` / the artifact evidence spine) and the
   dataset's licence terms as facts; a connector whose dataset's terms refuse
   the deployment's use class refuses the stream, naming the terms.
6. **People are not a query type.** No stream maps onto a person class; no
   fix, track or event names a natural person as its subject. A feed that
   carries person data is out of scope for the connector, not filtered at
   query time.

## Cross-repo rows this contract feeds

- scion-sdk: the live-feed source-adapter convention (bounded sweeps,
  durable receipts, credit governors as governed facts) — planned `SCION-`
  rows, extending the ARBORA-FLEET-R008.2 live-feed hook.
- arbora: the served `world.*` operation family over the R003 query method —
  planned `ARBORA-` rows, following the ARBORA-FLEET-R084 served-read pattern.
- Connector repos: each `CONN-*` spec cites this contract and the medulla
  rows it maps onto.
