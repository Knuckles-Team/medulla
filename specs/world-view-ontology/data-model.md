# MEDULLA-WORLD-VIEW — Data model

Spatial facts of one tenant, in the durable graph (MEDULLA-WORLD-VIEW-R001, MEDULLA-WORLD-VIEW-R002, MEDULLA-WORLD-VIEW-R004).

## Classes (extension of the core ontology)

- `District`: one served district. Buildings sit in it through the core `locatedIn`.
- `Building`: one connector's building. It carries `position` (`positionX`, `positionZ`) and an extent (`extentWidth`, `extentDepth`).
- `Room`: one interior unit of a building, reached by `hasInterior`.
- `Street`: one walkable route. It is vocabulary only. The derived layout produces no street, and the vocabulary has no street-vertex term.
- `CityPresence`: one `npc`, `ai` or `human` standing at a world position (MEDULLA-WORLD-VIEW-R004).

## Relations and properties

- `locatedIn` is the core relation. The module reuses it and does not redeclare it.
- `position` has the sub-properties `positionX` and `positionZ`. `extentWidth` and `extentDepth` apply to a building.
- `hasInterior` links a building to a room.
- `serverId` and `overrideReason` describe a stored override.

## Stored versus derived

- Stored: manual overrides only. Each is the node `world:override:<server_id>` with `server_id`, `position_x`, `position_z` and `override_reason`.
  District and plot stay derived (MEDULLA-WORLD-VIEW-R002).
- Stored: one `CityPresence` node per presence. A person's node is `world:presence:human:<subject>` (MEDULLA-WORLD-VIEW-R004.1).
  It carries `presence_kind`, `presence_subject`, `world_x`, `world_y`, `heading`, `activity_state`, `target_ref`, `observed_at`, `expires_at` and `revision`.
- Derived, never stored: the default placement of every connector, computed on each read from the connector catalog (server id and group).
