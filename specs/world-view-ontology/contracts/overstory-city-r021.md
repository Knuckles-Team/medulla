# Contract — the city's Medulla-backed world layout (CITY-WORLD-R021)

One cross-repo seam: the city engine's world layout row consumes this spec's
vocabulary and layout. The read travels through arbora's served layout read
(ARBORA-FLEET-R084). The city view moved from overstory to arbora-city, so the
consumer row is `CITY-WORLD-R021`.

Provider: medulla MEDULLA-WORLD-VIEW-R003
Consumer: arbora-city CITY-WORLD-R021

## Wire shape

- The city receives the layout through arbora's served layout read. This
  contract fixes what Medulla provides behind that read.
- Spatial facts use the world-view vocabulary (MEDULLA-WORLD-VIEW-R001). The
  city graph and the Medulla graph share one model of space.
- The layout is the `WorldEnvelope` of MEDULLA-WORLD-VIEW-R003: districts,
  buildings and stale overrides. It carries no rooms and no streets.
- The read is single-tenant and stable. The same catalog and overrides give
  an equal envelope, so recorded sessions replay.

## Refusal codes

- `WORLD_VIEW_DUPLICATE_SERVER` and `WORLD_VIEW_REASON_REQUIRED`, as the
  arbora contract `arbora-fleet-r084.md` states.
- Both are `ValueError` messages of the Python client, not engine wire codes.
  A refused read returns no layout data.
- An operator edit of a building position is an override written with
  `OverrideStore.put` and a stated reason (MEDULLA-WORLD-VIEW-R002). Removing
  the override restores the derived placement.

## Authoritative types

`WorldEnvelope`, `WorldDistrict` and `WorldBuilding` in `medulla/world_view.py`.

## Test vectors

`tests/test_world_view_layout.py::test_world_envelope_is_derived_overridden_and_read_only`
holds the envelope vectors.
