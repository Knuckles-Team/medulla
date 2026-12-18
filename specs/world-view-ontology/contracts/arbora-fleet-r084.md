# Contract — arbora's served city layout read (ARBORA-FLEET-R084)

One cross-repo seam: the arbora spec `fleet-catalog-and-tools` serves the city
layout read. This spec provides the spatial vocabulary, the placement rule and
the stored overrides behind it.

Provider: medulla MEDULLA-WORLD-VIEW-R003
Consumer: arbora ARBORA-FLEET-R084

## Wire shape

- The engine has no spatial method. The layout is a client read over existing
  graph methods (MEDULLA-WORLD-VIEW-R003).
- Input: the connector catalog as `CatalogEntry(server_id, group)` values.
  The tenant and principal come from the connection, so no request carries them.
- The read derives the placements, reads the stored overrides with
  `GetNodesByLabel` and applies them. It writes nothing.
- Response: `dataclasses.asdict` of `WorldEnvelope`, tuples as JSON arrays.
  The fields are `version`, `districts`, `buildings` and `stale_overrides`.
- A district is `name` and `index`. A building is `server_id`, `district`,
  `plot`, `x`, `z`, `overridden` and `reason`.
- The envelope carries no rooms and no streets. The derived layout produces
  only buildings.
- The same catalog and overrides give an equal envelope, so a recorded
  session replays against it without a second registry.

## Refusal codes

- `WORLD_VIEW_DUPLICATE_SERVER`: the catalog names one server id twice.
- `WORLD_VIEW_REASON_REQUIRED`: a stored override has a blank reason.
- Both are `ValueError` messages of the Python client, not engine wire codes.
- Arbora owns its own served refusals, such as `UNAVAILABLE` when the city
  port is not bound. This spec does not define them.
- No other refusal exists. An empty catalog gives an empty envelope, not an
  error. There is one layout per tenant, so no unknown-layout case exists.

## Pin lag

Arbora computes the placement with a local copy of the rule until its pinned
engine release carries `medulla.world_view` (D-3). The local copy must give the
same envelope for the same catalog and overrides. The re-pin deletes the copy.

## Authoritative types

`CatalogEntry`, `Override`, `Layout`, `WorldDistrict`, `WorldBuilding` and
`WorldEnvelope` in `medulla/world_view.py`. `WORLD_ENVELOPE_VERSION` names the
wire shape version.

## Test vectors

`tests/test_world_view_layout.py::test_world_envelope_is_derived_overridden_and_read_only`
holds the catalog, override and envelope vectors that both sides test against.
