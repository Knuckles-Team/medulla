# MEDULLA-WORLD-VIEW test spec

Governing spec: [spec.md](spec.md).

## Positive tests

- `tests/test_world_view_ontology.py::test_spatial_classes_extend_the_core_ontology`
  — loads the packaged world-view module (`worldview-v1.ttl`) and asserts:
  the module IRI is declared; `District`, `Building`, `Room`, `Street` are
  classes under the core namespace whose only parent is the core `Place`;
  `hasInterior` and `position` are declared; `locatedIn` is the core relation
  and is not redeclared; no identity, memory, orchestration or store class is
  introduced. Bound: `MEDULLA-WORLD-VIEW-R001`.
- `tests/test_world_view_layout.py::test_derived_placement_is_never_stored`
  (planned) — derives the layout for a tenant catalog (asserts districts
  grouped by catalog group and deterministic plot positions); adds one connector
  and asserts the derived placement changed while the stored facts contain
  only overrides; stores one override and asserts it supersedes the derived
  placement; removes the connector and asserts the override is reported
  stale, never applied. Bound: `MEDULLA-WORLD-VIEW-R002`.
- `tests/test_world_view_layout.py::test_world_envelope_is_derived_overridden_and_read_only`
  (planned) - reads the layout envelope (districts, buildings in placement
  order, `overridden` and `reason`, stale overrides) over the in-memory fake
  client, asserts an empty catalog gives the empty envelope and that the read
  sent no write. Bound: `MEDULLA-WORLD-VIEW-R003`.

- `MEDULLA-WORLD-VIEW-R005` is retired: its module and tests belong to `MEDULLA-CQ-XSRC-R013`.
- `crates/medulla-core/tests/robotics_module.rs::robot_classes_resolve`
  (planned) — declares a robot device class under the module and asserts the
  class has a core parent; a class without one refuses ONTOLOGY_ORPHAN Bound: `MEDULLA-WORLD-VIEW-R006`.
- `crates/medulla-core/tests/land_development_module.rs::classes_resolve_with_authority_rows`
  (planned) — asserts every data-family record class has a typed core parent
  and an authority row; a class without one refuses ONTOLOGY_ORPHAN Bound: `MEDULLA-WORLD-VIEW-R007`.

## Negative and boundary cases

- A catalog with zero connectors derives an empty layout (no district), not
  an error (R002).
- An override for a connector absent from the catalog is reported stale and
  excluded from the served layout (R002/R003).
- A second tenant's layout is never visible to the first: the tenant comes from the connection, so the envelope read carries no tenant parameter (R003).

## Quality and release proof

- The vocabulary module keeps the existing ontology-gate checks green
  (no duplicate authority, one module per domain).
- No benchmark row (D-5): the engine serves no spatial method (R003). The override read stops at 1000 `Building` nodes. The presence read stops at 10000 nodes. Neither read refuses when it truncates.

- `MEDULLA-WORLD-VIEW-R004`: `tests/test_world_view_city_state.py::test_snapshot_is_revisioned_and_heartbeat_is_subject_bound_and_fenced` and `::test_heartbeat_stores_activity_and_target_and_refuses_unknown_values` (L2) (planned): proves an unknown `activity_state` refuses `INVALID_ARGUMENT`; a stale revision refuses `REVISION_CONFLICT`; another subject's write refuses; an expired human node is absent from the snapshot.
- `MEDULLA-WORLD-VIEW-R004.2`: `tests/test_world_view_city_state.py::test_snapshot_is_revisioned_and_heartbeat_is_subject_bound_and_fenced` (L2): proves the revision is the highest entity revision, the clock instant is reported, an expired human node is absent and the layout revision follows the stored overrides.
  - Tests: `tests/test_world_view_city_state.py::test_snapshot_is_revisioned_and_heartbeat_is_subject_bound_and_fenced`.
  - Fixture: the in-memory `_Graph` transport of the test file (`CreateNodeIfAbsent`, `CompareAndSetNodeFields` and `GetNodesByLabel` with the engine node semantics), the clock `NOW = 2026-11-28T12:00:00+00:00`, one `npc` node `world:presence:npc:baker` at revision 7 and one human heartbeat at revision 2.
  - Asserts: an empty city gives `revision == 0` and `entities == ()`; with the npc at revision 7 the snapshot `revision == 7` and `simulated_at == NOW.isoformat()`; the human entity has `expires_at == (NOW + HEARTBEAT_TTL).isoformat()`; at `NOW + 61 seconds` only the npc remains; `layout_revision == 0` without overrides, `layout_revision_of([Override("alpha", 1, 2, "moved")]) != 0`, and the value differs when `z` changes from 2 to 3.
  - Negative: a node without `presence_kind` makes `snapshot` raise `KeyError` and return no partial snapshot (new case `tests/test_world_view_city_state.py::test_snapshot_of_a_node_without_a_required_property_raises`, which asserts `pytest.raises(KeyError)` and zero sends other than the one `GetNodesByLabel`).
- `MEDULLA-WORLD-VIEW-R004.3`: `tests/test_world_view_city_state.py::test_snapshot_is_revisioned_and_heartbeat_is_subject_bound_and_fenced` and `tests/test_world_view_city_state.py::test_heartbeat_stores_activity_and_target_and_refuses_unknown_values` (L2): proves the create, the fenced update, each refusal and no write on a refusal.
  - Tests: `tests/test_world_view_city_state.py::test_snapshot_is_revisioned_and_heartbeat_is_subject_bound_and_fenced`, `tests/test_world_view_city_state.py::test_heartbeat_stores_activity_and_target_and_refuses_unknown_values`.
  - Fixture: the in-memory `_Graph` transport, `SUBJECT = "principal:ada"`, the clock `NOW`, and a `CityStateWriter(transport, SUBJECT, clock)`.
  - Asserts: heartbeat at expected revision 0 returns 1 and at 1 returns 2; each of the five `ACTIVITY_STATES` is stored and read back; `target_ref=None` is read back as absent; a 128-character `target_ref` is accepted and returns the next revision; after a refusal the stored nodes equal the nodes before it and the count of sent requests is unchanged.
  - Negative: expected revision 1 when the node is at 2 refuses REVISION_CONFLICT; a second create at expected revision 0 refuses REVISION_CONFLICT; `subject="principal:grace"` refuses SUBJECT_ACCESS_DENIED with no request sent; `activity_state` of `swimming` or the empty string, and `target_ref` of the empty string, `has space`, 129 characters or a value containing `/` each refuse INVALID_ARGUMENT with no request sent.
- `MEDULLA-WORLD-VIEW-R004.1`: `tests/test_world_view_city_state.py::test_human_presence_id_is_the_one_name_the_writer_and_reader_use` (L2) (planned).
- `MEDULLA-WORLD-VIEW-R005`: retired; see `MEDULLA-CQ-XSRC-R013`.
- `MEDULLA-WORLD-VIEW-R006`: new: `crates/medulla-core/tests/robotics_module.rs::robot_classes_resolve` and new: `crates/medulla-core/tests/robotics_module.rs::robot_properties_have_domain_and_range` (L1, planned): prove the Outcome and the refusal of the row.
  - Tests: new: `crates/medulla-core/tests/robotics_module.rs::robot_classes_resolve`, new: `crates/medulla-core/tests/robotics_module.rs::robot_properties_have_domain_and_range`.
  - Fixture: the source `core:robotics@1` of `GraphSchemaSources::default().core`, `parent_classes()` as defined in `crates/medulla-core/tests/connector_auto_onboard.rs`, and an in-test pack ontology of `ex:Rover rdfs:subClassOf :Robot` plus an in-test pack ontology of `ex:Stray a owl:Class` with no parent.
  - Asserts: the module declares `Robot`, `Controller` and `Mission` as `owl:Class` and `controlledBy`, `reportsTelemetryFor`, `performsMission` as `owl:ObjectProperty` with the domain and range of the row; `Robot` reaches `infrastructure#Device`, `Controller` reaches `core#SoftwareComponent` and `Mission` reaches `core#WorkItem` through `rdfs:subClassOf`; `ontology_orphan_classes(&[rover_ontology], &parents)` returns an empty list.
  - Negative: `ontology_orphan_classes(&[stray_ontology], &parents)` returns exactly `[ex:Stray]`, the list the pack import turns into ONTOLOGY_ORPHAN (the served refusal is proven by `MEDULLA-TYPED-PACKS-R105.1`).
- `MEDULLA-WORLD-VIEW-R007`: new: `crates/medulla-core/tests/land_development_module.rs::classes_resolve_with_authority_rows` (L1, planned): proves the Outcome and the refusal of the row.
  - Tests: new: `crates/medulla-core/tests/land_development_module.rs::classes_resolve_with_authority_rows`, new: `crates/medulla-core/tests/land_development_module.rs::an_unparented_class_is_an_orphan`.
  - Fixture: the source `core:land-development@1` of `GraphSchemaSources::default().core`, `parent_classes()` as defined in `crates/medulla-core/tests/connector_auto_onboard.rs`, and `crates/medulla-core/tests/fixtures/land_development_authority_seed.ttl`, which holds one connection and one metadata contract and, for each of the 19 classes, the five-statement pattern of `xsaa:supplier-erpnext` in `crates/medulla-core/tests/fixtures/cross_source_authority_seed.ttl` (a `vg:VirtualMapping` with entity `<lowercase class name>` and key field `<entity>.id`, its `vg:PredicateFieldPair`, and a `vg:SourceAuthority` with `vg:authorityRank 1`, `vg:authorityContract "mcp"` and `vg:authorityFor` the class).
  - Asserts: the module declares exactly the 19 classes; each class has the parent named in the row and reaches a class of `core:foundation@1` through `rdfs:subClassOf`; the module declares no `owl:imports`; `ontology_orphan_classes` over the module text returns an empty list; the seed holds exactly 19 `vg:SourceAuthority` rows and one `vg:authorityFor` per class; `medulla_shacl::validate_turtle` of the seed against `crates/medulla-core/ontology/virtual_graph-v1.shapes.ttl` reports `conforms == true`.
  - Negative: a pack ontology of `ex:Plot a owl:Class` with no parent returns `[ex:Plot]` from `ontology_orphan_classes`, the list the pack import turns into ONTOLOGY_ORPHAN (the served refusal is proven by `MEDULLA-TYPED-PACKS-R105.1`); the same seed with one `vg:authorityMapping` removed does not conform (the failed case is `an_unparented_class_is_an_orphan` for the first and an inline assertion in `classes_resolve_with_authority_rows` for the second).

## Failure modes

| Row | Invalid input | Missing dependency | Concurrency or race | Partial failure | Retry and idempotency | Timeout or limit | Authz boundary | Upgrade, migration, rollback |
|---|---|---|---|---|---|---|---|---|
| `MEDULLA-WORLD-VIEW-R001` | n/a: the module is a fixed file compiled into the engine; no caller input reaches it | n/a: `include_str!` fails the build when the file is absent, and `:Place` ships in the same catalog | n/a: the catalog builds once behind a `OnceLock` | n/a: the module loads whole or the build fails; nothing is written | n/a: a static catalog; a rebuild gives the same module | n/a: an in-memory string with no network or loop | n/a: vocabulary text grants nothing and serves no method | n/a: the terms are additive in version 1; override nodes keep plain property names, so a rollback strands no data |
| `MEDULLA-WORLD-VIEW-R002` | MEDULLA-WORLD-VIEW-R002 (a duplicate server id or a blank reason refuses) | n/a: the caller passes the catalog; an empty catalog derives an empty layout | n/a: `put` writes one node per server id, so the last writer wins on that node | n/a: each store call sends one request; no write spans two steps | n/a: a retried `put` rewrites the same node id with the same properties | MEDULLA-WORLD-VIEW-R002 (`list` reads at most 1000 `Building` nodes) | n/a: the connection carries tenant and principal; the dispatch chokepoint authorizes each send | n/a: placement is derived on read, so no stored layout migrates |
| `MEDULLA-WORLD-VIEW-R003` | MEDULLA-WORLD-VIEW-R002 (a duplicate server id refuses before the override read) | MEDULLA-WORLD-VIEW-R002 (the override read is the one dependency; an empty catalog gives the empty envelope) | n/a: one read and pure functions; nothing shared is written | n/a: a failed override read raises, and no partial envelope returns | n/a: the read writes nothing; a repeat gives the same envelope | MEDULLA-WORLD-VIEW-R002 (the override read caps at 1000 nodes) | n/a: the tenant comes from the connection; the dispatch chokepoint authorizes the read | n/a: `WORLD_ENVELOPE_VERSION` names the wire shape; nothing is stored |
| `MEDULLA-WORLD-VIEW-R004.1` | MEDULLA-WORLD-VIEW-R004.1 (an empty subject refuses `INVALID_ARGUMENT`) | n/a: a pure function with no clock and no client | n/a: a pure function with no shared state | n/a: it returns a string and writes nothing | n/a: the same subject gives the same id | n/a: one string format with no loop, read or write | n/a: an id grants nothing; the heartbeat writer refuses another subject | n/a: a changed id format strands only human nodes, which expire after 60 seconds |
| `MEDULLA-WORLD-VIEW-R004.2` | n/a: the read takes no caller value except the ignored `tenant` | MEDULLA-WORLD-VIEW-R002 (`layout_revision` needs the override read; with no store it is 0) | n/a: one read of a stored set; the snapshot answers for one clock instant | n/a: a node without a required property raises and no partial snapshot returns | n/a: the read writes nothing, so a repeat is safe | MEDULLA-WORLD-VIEW-R004.2 (the read stops at 10000 nodes without a refusal) | n/a: the tenant comes from the connection; the dispatch chokepoint authorizes the read | n/a: the node properties are the stored form; the read adds no migration |
| `MEDULLA-WORLD-VIEW-R004.3` | MEDULLA-WORLD-VIEW-R004.3 (a bad `activity_state` or `target_ref` refuses `INVALID_ARGUMENT` before any write) | MEDULLA-WORLD-VIEW-R004.1 (the node id comes from `human_presence_id`; an absent node refuses `REVISION_CONFLICT`) | MEDULLA-WORLD-VIEW-R004.3 (`CompareAndSetNodeFields` on `:revision` fences two writers; the loser refuses `REVISION_CONFLICT`) | n/a: each heartbeat sends one atomic request, so no write spans two steps | MEDULLA-WORLD-VIEW-R004.3 (a replay with the old expected revision refuses `REVISION_CONFLICT`, so one writer wins) | n/a: one request with the client deadline of the connection | MEDULLA-WORLD-VIEW-R004.3 (a subject other than the principal refuses `SUBJECT_ACCESS_DENIED`; the engine write policy is `node:write`) | n/a: the node is created at revision 1 and expires after 60 seconds, so a rollback strands no data |
| `MEDULLA-WORLD-VIEW-R006` | n/a: the module is a fixed file compiled into the engine; no caller input reaches it. | n/a: the module this row appends to is created and registered by the robotics-modalities module row, so this row lands after it. | n/a: the module loads at bootstrap. | n/a: the module declares vocabulary only; a class without a core parent refuses ONTOLOGY_ORPHAN at the catalog orphan check. | n/a: the module load is idempotent; a rerun loads the same file. | n/a: the module loads at bootstrap. | n/a: the module is engine vocabulary; the caller chain is the connector pack load under the tenant of the connection. | n/a: the module is a new file in the core ontology list; a rollback restores the previous list and the robot classes become unknown vocabulary, never deleted. |
| `MEDULLA-WORLD-VIEW-R007` | n/a: the module is a fixed file compiled into the engine; no caller input reaches it. | n/a: the module has no dependency of its own and its parents `:Place`, `:Document`, `:Event` and `:Observation` ship in `core:foundation@1`. | n/a: the module loads at bootstrap. | n/a: the module declares vocabulary only; a class without a core parent or an authority row refuses ONTOLOGY_ORPHAN at the catalog orphan check. | n/a: the module load is idempotent; a rerun loads the same file. | n/a: the module loads at bootstrap. | n/a: the module is engine vocabulary; the caller chain is the connector pack load and the served `Method::SourceCoverage` under the tenant of the connection. | n/a: the module is a new file in the core ontology list; a rollback restores the previous list and the land-development classes become unknown vocabulary, never deleted. |
