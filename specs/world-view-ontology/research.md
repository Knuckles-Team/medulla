# MEDULLA-WORLD-VIEW — Research

Questions asked before the design, and what the code and the existing specs showed.

## Where do spatial terms belong?

Searched the vocabulary specs (orchestration-vocabulary, data-platform-vocabulary,
supply-chain-vocabulary, media-and-personal-vocabulary) for spatial classes or
relations. None defines `District`, `Building`, `Room`, `Street` or the relations
`locatedIn`, `position`, `hasInterior`. `federated-query-and-reasoning` names a
world view only as a query subject, not as a vocabulary owner. Conclusion: no
existing spec owns the spatial vocabulary; this spec is the owner, and the
classes register under the shared ontology base beside the existing modules.

## What are the endpoints of the spatial relations?

The core and orchestration vocabularies already model the entities space points
at: agents and staffing (MEDULLA-ORCH-VOCAB-R002), agent definitions and prompt
templates (MEDULLA-ORCH-VOCAB-R800), connector packs via the fleet catalog
(ARBORA-FLEET-R040), and agent memory (MEDULLA-DATAPLAT-VOCAB-R001). The spatial
extension adds only the spatial classes and relations; it reuses those classes
as relation endpoints and creates no parallel identity, memory or
orchestration model.

## Stored facts versus derived placement

Storing the derived placement would let the city drift from the fleet: a
connector added or removed in the catalog would require a write to keep the
layout honest. The design keeps derived placement outside the store (computed
from the server id and group on every read) and stores only manual overrides,
each with a stated reason. A stored override for a connector that left the
catalog is reported stale and never applied.

## What does the consumer receive?

One served method, one tenant, a stable envelope: districts, buildings, rooms,
streets, the three relations, and the active overrides. Recorded sessions can
be replayed against the same envelope without a second registry. The method
joins the engine's existing typed-query envelope; no second wire format is
invented for the city.

## Review

- Author: the crate-split spec lane, which re-pointed paths and added row clauses
- Reviewer: independent-review-split-B
- R-1: R002 marked `test_derived_placement_is_never_stored` planned, but it exists in `tests/test_world_view_layout.py`. Closed by: MEDULLA-WORLD-VIEW-R002
- R-2: R003 marked `test_world_envelope_is_derived_overridden_and_read_only` planned, but it exists. Closed by: MEDULLA-WORLD-VIEW-R003
- R-3: R001 Outcome ran past 20 words; the module, classes and `worldview` core entry were checked and hold. Closed by: MEDULLA-WORLD-VIEW-R001
The engine gains no spatial method (MEDULLA-WORLD-VIEW-R003). A second served
method would be a second route for one read and a wire change. The consumer
receives a `WorldEnvelope`: districts, buildings and stale overrides. Recorded
sessions replay against equal envelopes without a second registry.

## Grounding

- Vocabulary: `crates/medulla-core/ontology/worldview-v1.ttl:374` declares the module IRI, and `:482` to `:498` declare the four spatial classes under `:Place`.
- Properties: `crates/medulla-core/ontology/worldview-v1.ttl:502` (`:hasInterior`), `:508` (`:position`), `:539` (`:serverId`) and `:545` (`:overrideReason`).
- City presence: `crates/medulla-core/ontology/worldview-v1.ttl:551` declares `:CityPresence`; `:observedAt` and `:revision` stay declared once elsewhere.
- Catalog entry: `crates/medulla-graph-schema-sources/src/lib.rs` registers the `worldview` module in `core_specs`.
- Catalog path: `crates/medulla-graph-schema-sources/src/lib.rs` (`Default`) reaches `:1008` (`current_core_catalog`), built once.
- Python serving: `medulla/ontology/__init__.py:75` (`module_files`) serves the same file.
- Placement: `medulla/world_view.py:78` (`derive_placements`) refuses a duplicate server id at `:84`.
- Overrides: `medulla/world_view.py:61` refuses a blank reason; `:107` (`apply_overrides`) lists stale overrides.
- Override store: `medulla/world_view.py:139` (`OverrideStore`) writes one node per server id and reads at most 1000 nodes at `:167`.
- Envelope: `medulla/world_view.py:223` (`build_world_envelope`) and `:263` (`read_world_envelope`), which sends no write.
- City state: `medulla/world_view.py:282` (`human_presence_id`), `:383` (`CityStateReader.snapshot`) and `:428` (`CityStateWriter.heartbeat`).
- Reader filter: `medulla/world_view.py:393` keeps every node under the `world:presence:` prefix.
- Exports: `medulla/__init__.py:89` exports the world-view names.
- RPC bound: `medulla/client.py:12882` sets the default per-request timeout of 60 seconds.
- Write policy: `crates/medulla-capabilities/src/domains/graph.rs:8` declares `AddNode` as a `node:write` method.
- Presence guards: `medulla/world_view.py:413` (`CityStateWriter`) checks the subject, the activity state and the target before any write.
- Presence expiry: `medulla/world_view.py:383` drops an expired `human` node on read and never deletes it.
- Create and fence: `crates/medulla-capabilities/src/domains/graph.rs:9` and `:15` declare `CreateNodeIfAbsent` and `CompareAndSetNodeFields` as `node:write` methods.
- Tests: `tests/test_world_view_ontology.py:49`, `tests/test_world_view_layout.py:46` and `:114`, `tests/test_world_view_city_state.py:103`, `:150` and `:188`.

## Assumptions

- A-1: The world view is one ontology module, not a separate spatial module. Status: resolved-by-fact `crates/medulla-graph-schema-sources/src/lib.rs:1737`. Decision: the spatial terms live in `worldview-v1.ttl` (MEDULLA-WORLD-VIEW-R001).
- A-2: Derived placement is never stored. Status: resolved-by-fact `medulla/world_view.py:78`. Decision: only `OverrideStore` writes, and the placement is computed on each read.
- A-3: The tenant and principal come from the connection. Status: resolved-by-fact `medulla/world_view.py:139`. Decision: no call carries a tenant parameter.
- A-4: The engine gains no spatial method. Status: decided D-1. Decision: the envelope is a client read over `GetNodesByLabel`.
- A-5: The engine write policy is the authorization boundary for a presence write. Status: decided D-4. Decision: the client subject guard adds a check and replaces none.

## Gap sweep

- crud: MEDULLA-WORLD-VIEW-R002
- consumers: MEDULLA-WORLD-VIEW-R003
- config: n/a: the layout constants are code constants, and no setting changes them
- docs: n/a: the module docstrings and this spec are the only documentation the rows need
- observability: n/a: the client functions add no metric or trace; each engine call is traced by the engine
- security-privacy: MEDULLA-WORLD-VIEW-R004.3
- performance: MEDULLA-WORLD-VIEW-R002
- deploy: n/a: the vocabulary ships in the engine build and the functions ship in the Python package
- non-goals: MEDULLA-WORLD-VIEW-R003

## Contradictions

- same-repo: C-1, C-2, C-3, C-4
- cross-repo-index: C-5, C-6
- constitution: C-7, C-8
- ecosystem-boundaries: C-7 and C-12; the city line puts facts in the engine. It puts serving in arbora. The rows follow both
- C-1: The old research text and both contracts described one served spatial method with rooms, streets and unknown-tenant refusals. MEDULLA-WORLD-VIEW-R003 decides no method, buildings only and no new refusal. Resolution: decided D-1; the research text and both contracts now state the R003 envelope.
- C-2: MEDULLA-WORLD-VIEW-R004.1 said the reader names the node through `human_presence_id`. `medulla/world_view.py:393` filters by prefix instead. Resolution: resolved; the R004.1 row text now states the code.
- C-3: `data-model.md` said a stored override holds district and plot. `medulla/world_view.py:147` stores four properties only. Resolution: resolved; `data-model.md` now lists the stored properties.
- C-4: `test-spec.md` said districts group by capability. `medulla/world_view.py:88` groups by catalog group. Resolution: resolved; the test-spec text now says catalog group.
- C-5: `contracts/overstory-city-r021.md` named the consumer `OVERSTORY-CITY-R021`, which the cross-repo index does not hold. Resolution: decided D-2; the contract names `CITY-WORLD-R021` in arbora-city.
- C-6: `ARBORA-FLEET-R084` keeps a local copy of the placement rule until its pinned release carries `medulla.world_view`. Resolution: decided D-3; the arbora row owns its pin-lag guard and deletes the copy at the re-pin.
- C-7: Constitution R-I puts facts, query and decisions in native Rust, while these rows add Python client code. The boundaries table allows the engine's own Python client. Resolution: decided D-4.
- C-8: Constitution R-III asks each row for latency and memory budgets and a benchmark, and these rows name none. Resolution: decided D-5.
- C-9: Five spec files still described one served spatial method. They also described an unknown-tenant refusal, street vertices and districts by capability. Resolution: resolved; the five files now state the R003 envelope, and `data-model.md` names the street as vocabulary only.
- C-10: `spec.md` and `plan.md` named `OVERSTORY-CITY-R021` and a test file `test_world_view_served.py` that does not exist. Resolution: resolved; both name `CITY-WORLD-R021` and `test_world_view_layout.py`.
- C-11: R004 held the snapshot and heartbeat behaviour. Only R004.1 was a leaf row. Neither behaviour had a trigger, a refusal list or a failure-mode line. Resolution: resolved; R004.2 and R004.3 now carry them.
- C-12: The arbora-city row `CITY-WORLD-R021` still says the served spatial query lives in Medulla. D-1 decides no such method exists. Resolution: decided D-6; the arbora-city owner corrects that wording.
- C-13: After a person's node expires, the snapshot omits it but the node stays. A returning client at expected revision 0 gets `REVISION_CONFLICT`. Resolution: decided D-7.
- C-14: The override read takes the first 1000 nodes labelled `Building` and keeps those with the override prefix. A tenant with more `Building` nodes can lose overrides without a refusal. Resolution: decided D-5.

## Decisions

- D-1: The engine gains no spatial method. MEDULLA-WORLD-VIEW-R003 and its code govern the envelope, and every text in this spec follows it.
- D-2: The city view moved from overstory to arbora-city. The seam contract names `CITY-WORLD-R021` and keeps its file name.
- D-3: One placement rule lives in `medulla/world_view.py:78`. A consumer copy is temporary and belongs to the consumer row.
- D-4: `medulla/world_view.py` is part of the engine's own Python client, which the boundaries table allows. The engine stays the only store, and every write is an existing engine method. Placement is a projection of arbora's catalog, not an engine fact. Two checks do run in the client: the subject guard and the input validation of a heartbeat. The engine write policy (`node:write`) is the real authorization boundary, and the guard is a convenience for arbora's handler. Moving the guard into a Rust method is a follow-up for the owner. This spec adds no Rust method, because D-1 forbids a second route.
- D-5: This pass adds no budget numbers, because no benchmark measures them yet. The next change to these rows adds budgets and names its benchmark. Until then each read has a node limit and each request has the client deadline. The override read stops at 1000 `Building` nodes and the presence read at 10000 nodes. Neither read refuses when it truncates. The owner adds a paged read or a typed refusal.
- D-6: The arbora-city owner rewrites the `CITY-WORLD-R021` wording about a served spatial query. This spec cannot edit that row.
- D-7: This spec adds no reaper and no re-create path for an expired node. The caller keeps the last revision it received and sends it with the next heartbeat. A caller that lost it cannot resume. The owner adds a rule, such as a create that replaces an expired node.

## Alternatives

- A served spatial query method in the engine. Rejected: it is a second route for one read and a wire change.
- Storing the derived placement. Rejected: the layout would drift from the catalog and need a write per catalog change.
- A separate spatial ontology module. Rejected: the world view is one domain, so it is one module.

## Review

- Author: spec-readiness author agent WVO
- Reviewer: spec-readiness reviewer agent WVO-R
- R-1: The checked rows were R001 to R004.1. Every Refuses code, trigger and outcome matched `medulla/world_view.py`. Closed by: MEDULLA-WORLD-VIEW-R002
- R-2: `spec.md`, `plan.md`, `quickstart.md`, `data-model.md` and `tasks.md` contradicted R003 and the code (C-9, C-10). Closed by: MEDULLA-WORLD-VIEW-R003
- R-3: R004 held the snapshot and heartbeat behaviour with no leaf row (C-11). Closed by: MEDULLA-WORLD-VIEW-R004.3
- R-4: D-4 claimed the module decides nothing, but the heartbeat guards the subject in the client. D-4 now says so. Closed by: decided D-4
- R-5: D-5 exempted the rows from budgets without limits that refuse, and the override read truncates silently (C-14). Closed by: decided D-5
- R-6: The contracts lacked the arbora-owned refusals, the pin lag and the override edit path. Closed by: MEDULLA-WORLD-VIEW-R003
- R-7: `CITY-WORLD-R021` exists in the cross-repo index, and `OVERSTORY-CITY-R021` does not. The consumer wording is stale (C-12). Closed by: decided D-6
- R-8: An expired person cannot resume at revision 0 (C-13). Closed by: decided D-7
