# Contract — Connector mapping onto the geospatial vocabulary

Provider: medulla `MEDULLA-GEOSPATIAL-R001` (the vocabulary module) and
`MEDULLA-GEOSPATIAL-R002` (the shapes).
Consumers: geospatial connector repos (`CONN-SEISMIC-EVENTS`,
`CONN-FLIGHT-SOURCES`, and the future maritime, orbital, weather, fire,
air-quality, camera, imagery, news, transit and static-infra repos);
scion-sdk's live-feed source adapter convention (planned `SCION-` rows).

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

## Refusals the contract names

- A stream whose `ontology_class` hint names a class no module declares →
  certification refuses, naming the hint.
- A stream that re-declares a domain class in its own ontology → the
  connector gate refuses (duplicate authority).
- An estimated geometry served without `estimateKind` → SHACL refuses.
- A window fact absent for a high-cadence feed → the feed is admitted with
  the engine's default window until an operator states one (R005).

## Cross-repo rows this contract feeds

- scion-sdk: the live-feed source-adapter convention (bounded sweeps,
  durable receipts, credit governors as governed facts) — planned `SCION-`
  rows, extending the ARBORA-FLEET-R008.2 live-feed hook.
- arbora: the served `world.*` operation family over the R003 query method —
  planned `ARBORA-` rows, following the ARBORA-FLEET-R084 served-read pattern.
- Connector repos: each `CONN-*` spec cites this contract and the medulla
  rows it maps onto.
