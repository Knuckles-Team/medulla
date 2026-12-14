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

- `crates/medulla-rdf/tests/link_keys_module.rs::key_node_joins_two_records`
  (planned) — lands a key node with two records linking to it and asserts both
  records are reachable from each other through the key node, and that two
  contracts sharing a key id prefix refuse at the module shape Bound: `MEDULLA-WORLD-VIEW-R005`.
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
- `MEDULLA-WORLD-VIEW-R004.2`: `tests/test_world_view_city_state.py::test_snapshot_is_revisioned_and_heartbeat_is_subject_bound_and_fenced` (L2) (planned): proves the revision is the highest entity revision, the clock instant is reported, and the layout revision follows the stored overrides.
- `MEDULLA-WORLD-VIEW-R004.3`: `tests/test_world_view_city_state.py::test_snapshot_is_revisioned_and_heartbeat_is_subject_bound_and_fenced` and `::test_heartbeat_stores_activity_and_target_and_refuses_unknown_values` (L2) (planned): proves the create, the fenced update, `REVISION_CONFLICT` on a second create, and no write on a refusal.
- `MEDULLA-WORLD-VIEW-R004.1`: `tests/test_world_view_city_state.py::test_human_presence_id_is_the_one_name_the_writer_and_reader_use` (L2) (planned).
- `MEDULLA-WORLD-VIEW-R005`: `crates/medulla-rdf/tests/link_keys_module.rs::key_node_joins_two_records` (planned): a key node joins two records that link to it, and two contracts sharing a key id prefix refuse at the module shape.
- `MEDULLA-WORLD-VIEW-R006`: `crates/medulla-core/tests/robotics_module.rs::robot_classes_resolve` (planned): a robot device class has a core parent; a class without one refuses ONTOLOGY_ORPHAN.
- `MEDULLA-WORLD-VIEW-R007`: `crates/medulla-core/tests/land_development_module.rs::classes_resolve_with_authority_rows` (planned): every data-family record class has a typed core parent and an authority row.

## Failure modes

| Row | Invalid input | Missing dependency | Concurrency or race | Partial failure | Retry and idempotency | Timeout or limit | Authz boundary | Upgrade, migration, rollback |
|---|---|---|---|---|---|---|---|---|
| `MEDULLA-WORLD-VIEW-R001` | n/a: the module is a fixed file compiled into the engine; no caller input reaches it | n/a: `include_str!` fails the build when the file is absent, and `:Place` ships in the same catalog | n/a: the catalog builds once behind a `OnceLock` | n/a: the module loads whole or the build fails; nothing is written | n/a: a static catalog; a rebuild gives the same module | n/a: an in-memory string with no network or loop | n/a: vocabulary text grants nothing and serves no method | n/a: the terms are additive in version 1; override nodes keep plain property names, so a rollback strands no data |
| `MEDULLA-WORLD-VIEW-R002` | MEDULLA-WORLD-VIEW-R002 (a duplicate server id or a blank reason refuses) | n/a: the caller passes the catalog; an empty catalog derives an empty layout | n/a: `put` writes one node per server id, so the last writer wins on that node | n/a: each store call sends one request; no write spans two steps | n/a: a retried `put` rewrites the same node id with the same properties | MEDULLA-WORLD-VIEW-R002 (`list` reads at most 1000 `Building` nodes) | n/a: the connection carries tenant and principal; the dispatch chokepoint authorizes each send | n/a: placement is derived on read, so no stored layout migrates |
| `MEDULLA-WORLD-VIEW-R003` | MEDULLA-WORLD-VIEW-R002 (a duplicate server id refuses before the override read) | MEDULLA-WORLD-VIEW-R002 (the override read is the one dependency; an empty catalog gives the empty envelope) | n/a: one read and pure functions; nothing shared is written | n/a: a failed override read raises, and no partial envelope returns | n/a: the read writes nothing; a repeat gives the same envelope | MEDULLA-WORLD-VIEW-R002 (the override read caps at 1000 nodes) | n/a: the tenant comes from the connection; the dispatch chokepoint authorizes the read | n/a: `WORLD_ENVELOPE_VERSION` names the wire shape; nothing is stored |
| `MEDULLA-WORLD-VIEW-R004.1` | MEDULLA-WORLD-VIEW-R004.1 (an empty subject refuses `INVALID_ARGUMENT`) | n/a: a pure function with no clock and no client | n/a: a pure function with no shared state | n/a: it returns a string and writes nothing | n/a: the same subject gives the same id | n/a: one string format with no loop, read or write | n/a: an id grants nothing; the heartbeat writer refuses another subject | n/a: a changed id format strands only human nodes, which expire after 60 seconds |
| `MEDULLA-WORLD-VIEW-R004.2` | n/a: the read takes no caller value except the ignored `tenant` | MEDULLA-WORLD-VIEW-R002 (`layout_revision` needs the override read; with no store it is 0) | n/a: one read of a stored set; the snapshot answers for one clock instant | n/a: a node without a required property raises and no partial snapshot returns | n/a: the read writes nothing, so a repeat is safe | MEDULLA-WORLD-VIEW-R004.2 (the read stops at 10000 nodes without a refusal) | n/a: the tenant comes from the connection; the dispatch chokepoint authorizes the read | n/a: the node properties are the stored form; the read adds no migration |
| `MEDULLA-WORLD-VIEW-R004.3` | MEDULLA-WORLD-VIEW-R004.3 (a bad `activity_state` or `target_ref` refuses `INVALID_ARGUMENT` before any write) | MEDULLA-WORLD-VIEW-R004.1 (the node id comes from `human_presence_id`; an absent node refuses `REVISION_CONFLICT`) | MEDULLA-WORLD-VIEW-R004.3 (`CompareAndSetNodeFields` on `:revision` fences two writers; the loser refuses `REVISION_CONFLICT`) | n/a: each heartbeat sends one atomic request, so no write spans two steps | MEDULLA-WORLD-VIEW-R004.3 (a replay with the old expected revision refuses `REVISION_CONFLICT`, so one writer wins) | n/a: one request with the client deadline of the connection | MEDULLA-WORLD-VIEW-R004.3 (a subject other than the principal refuses `SUBJECT_ACCESS_DENIED`; the engine write policy is `node:write`) | n/a: the node is created at revision 1 and expires after 60 seconds, so a rollback strands no data |
| `MEDULLA-WORLD-VIEW-R005` | n/a: the module is a fixed file compiled into the engine; no caller input reaches it. | n/a: the module loader attaches it in the same bootstrap list as `identity-links-v1.ttl`. | n/a: the module loads at bootstrap; two contracts sharing a key id prefix are refused by the module shape at load. | n/a: the module declares vocabulary only; a change set that links records through a key node is the connector's write, refused or accepted by the source rows. | n/a: the module load is idempotent; a rerun loads the same file. | n/a: the module loads at bootstrap. | n/a: the module is engine vocabulary; the caller chain is the connector sync path under the tenant of the connection. | n/a: the module is a new file in the core ontology list; a rollback restores the previous list, and the stored key nodes become unreachable vocabulary, never deleted. |
| `MEDULLA-WORLD-VIEW-R006` | n/a: the module is a fixed file compiled into the engine; no caller input reaches it. | n/a: the module is declared in the core bootstrap list; a robot-device link resolves the device classes this module carries. | n/a: the module loads at bootstrap. | n/a: the module declares vocabulary only; a class without a core parent refuses ONTOLOGY_ORPHAN at the catalog orphan check. | n/a: the module load is idempotent; a rerun loads the same file. | n/a: the module loads at bootstrap. | n/a: the module is engine vocabulary; the caller chain is the connector pack load under the tenant of the connection. | n/a: the module is a new file in the core ontology list; a rollback restores the previous list and the robot classes become unknown vocabulary, never deleted. |
| `MEDULLA-WORLD-VIEW-R007` | n/a: the module is a fixed file compiled into the engine; no caller input reaches it. | n/a: the module is declared in the core bootstrap list; the data-family connectors declare their record classes under it. | n/a: the module loads at bootstrap. | n/a: the module declares vocabulary only; a class without a core parent or an authority row refuses ONTOLOGY_ORPHAN at the catalog orphan check. | n/a: the module load is idempotent; a rerun loads the same file. | n/a: the module loads at bootstrap. | n/a: the module is engine vocabulary; the caller chain is the connector pack load and the served `Method::SourceCoverage` under the tenant of the connection. | n/a: the module is a new file in the core ontology list; a rollback restores the previous list and the land-development classes become unknown vocabulary, never deleted. |
