# MEDULLA-GEOSPATIAL data model

Governing spec: [spec.md](spec.md).

## Vocabulary module

IRI `https://knuckles-team.github.io/ontology/geospatial`, file
`crates/medulla-core/ontology/geospatial-v1.ttl`, loaded by the catalog
between `finance` and `government`. Namespace for classes and properties:
the core namespace `https://knuckles-team.github.io/ontology/core#` — the
module declares core-namespace terms, like every vocabulary module.

## Classes (20)

| Class | Parent | Meaning |
|---|---|---|
| `Aircraft` | `bfo:0000004` | A machine that flies; transponder-tracked; skos close-match Wikidata Q11173 |
| `Vessel` | `bfo:0000004` | A marine craft; AIS-tracked |
| `SpaceObject` | `bfo:0000004` | An orbiting object; element-set tracked |
| `GroundStation` | `bfo:0000004` | A fixed earth-side station serving space objects |
| `Camera` | `bfo:0000004` | A public observation camera |
| `Datacenter` | `bfo:0000004` | Bundled static-infrastructure site |
| `Dam` | `bfo:0000004` | Bundled static-infrastructure site |
| `SubmarineCable` | `bfo:0000004` | Bundled static-infrastructure line |
| `Airport` | `:Place` | A place of movement with ICAO/IATA identifiers |
| `Corridor` | `:Place` | A linear place of movement (airway, shipping lane) |
| `Airspace` | `:Place` | A defined volume of sky |
| `Fix` | `:Observation` | One observed position at one time from one source; skos close-match `sosa:Observation` |
| `Track` | `bfo:0000031` | The ordered record of one asset's fixes |
| `Prediction` | `bfo:0000031` | A propagated or forecast position |
| `ForecastCone` | `:Prediction` | A storm advisory's swept-area cone |
| `CoverageVolume` | `bfo:0000031` | A camera or sensor's estimated reach |
| `EarthquakeEvent` | `:Event` | A seismic event |
| `WildfireEvent` | `:Event` | An active fire or wildfire |
| `SpaceLaunchEvent` | `:Event` | A launch |
| `CycloneAdvisoryEvent` | `:Event` | One issued storm advisory |

Every class is declared by this module alone (core-closed gate: one home),
carries a label and a comment, and reaches `bfo:0000001` through its parent
chain (`:Observation` → `:Event` → `bfo:0000015` → `bfo:0000003` → root;
`bfo:0000004` → `bfo:0000002` → root; `bfo:0000031` → `bfo:0000002` → root).

## Properties (15)

| Property | Domain | Range | Notes |
|---|---|---|---|
| `geoLatitude` | `:Fix` | `xsd:decimal` | exact-match `wgs84:lat` |
| `geoLongitude` | `:Fix` | `xsd:decimal` | exact-match `wgs84:long` |
| `geoAltitudeMetres` | `:Fix` | `xsd:decimal` | exact-match `wgs84:alt`; datum named by the source |
| `courseOverGround` | `:Fix` | `xsd:decimal` | degrees, true north |
| `speedOverGround` | `:Fix` | `xsd:decimal` | unit named by the source |
| `fixSequence` | `:Fix` | `xsd:integer` | track order, never arrival order |
| `hasTrack` | `bfo:0000004` | `:Track` | asset → its track |
| `hasFix` | `:Track` | `:Fix` | track → one ordered fix |
| `predictedFor` | `:Prediction` | `bfo:0000001` | prediction → its subject |
| `ofCamera` | `:CoverageVolume` | `:Camera` | coverage → the camera |
| `registeredMark` | `bfo:0000004` | `xsd:string` | tail number / MMSI / catalog name |
| `operatedBy` | `bfo:0000004` | `bfo:0000001` | carrier, agency, warning center — an organization, never `:Person` |
| `basedAt` | `bfo:0000004` | `:Place` | home airport, port, station site |
| `eventMagnitude` | `:Event` | `xsd:decimal` | scale named by the source |
| `estimateKind` | `bfo:0000001` | `xsd:string` | `observed` \| `estimated` \| `derived` |

Reused, not re-declared: `:observedAt` (infrastructure-v1), `:occurredAt`
and `:locatedIn` (core-foundation), `:sourceRef` (documentation-v1),
`:confidence` (trm-v1), `:createdBy` (core-foundation), the `:TemporalFact`
bi-temporal pattern (core-foundation).

## Shapes (`geospatial-v1.shapes.ttl`)

| Shape | Targets | Enforces |
|---|---|---|
| `FixShape` | `:Fix` | requires `geoLatitude`, `geoLongitude`, `observedAt`; at most one sequence/course/speed |
| `TrackShape` | `:Track` | requires at least one `hasFix` |
| `PredictionShape` | `:Prediction`, `:ForecastCone` | requires `predictedFor` (IRI) |
| `CoverageVolumeShape` | `:CoverageVolume` | requires `ofCamera` (a `:Camera`) and `estimateKind` |
| `AssetMarkShape` | `:Aircraft`, `:Vessel`, `:SpaceObject`, `:GroundStation` | at most one mark, operator, base |
| `GeospatialEventShape` | the four event classes | requires `occurredAt` (Place IRI); at most one magnitude |
| `EstimateKindShape` | `sh:targetSubjectsOf :estimateKind` | the flag takes exactly the three kinds |

## Instance shapes (ABox, illustrative)

- An aircraft fix: `:Fix` with `:geoLatitude` 33.43, `:geoLongitude`
  -112.01, `:observedAt` the feed timestamp, `:courseOverGround`,
  `:speedOverGround`, `:fixSequence` 17, linked from its `:Track` through
  `:hasFix`; the asset carries `:registeredMark` "N123AB" and
  `:operatedBy` an `:Organization`.
- A satellite prediction: `:Prediction` with `:predictedFor` the
  `:SpaceObject`, recorded bi-temporally under the `:TemporalFact` pattern,
  `:estimateKind` "derived" (propagated), the method named in its evidence.
- A camera coverage volume: `:CoverageVolume` with `:ofCamera` the
  `:Camera`, `:estimateKind` "estimated", the estimate method named.
