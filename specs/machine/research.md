# MEDULLA-MACHINE — Research

Governing spec: [spec.md](spec.md). Findings are stated as capabilities and techniques. No external project is named.

## Finding 1: the core ontology holds five overlapping machine concepts

The core modules declare these machine-like classes today.

| Class | Module | Role today |
|---|---|---|
| `infra:Host` | infrastructure | A reachable compute node. Anchors host limits, `isHost`, `runsOn` and the supply-chain chain |
| `core:InfrastructureHost` | company infrastructure | A physical or virtual server. Parent of the SSH and orchestrator host classes of two connectors |
| `core:Server` | core foundation | A software server. Also the node type of the engine fleet registry |
| `infra:Node` | infrastructure | An orchestration cluster member, linked to a host by `isHost` |
| `kg:HardwareNode` | none | Named as a parent and a domain in the infrastructure module, but declared by no module |

Three connectors model the same box as unrelated records. A cross-connector question has no shared parent to ask.

## Finding 2: `core:Server` is two concepts

Seven connector packs use `core:Server` as the parent of a software server. Examples are a vault, a search engine, a message broker and a DNS server. The engine fleet registry stores one `Server` node per registered fleet server. A merge into the machine class turns each of those into a machine. Decision: `core:Server` stays and means a software server that offers a service. Only the machine meaning leaves it.

## Decision 1: the canonical class is `core:Machine`

| Candidate | Verdict | Reason |
|---|---|---|
| `Machine` | chosen | Neutral. It covers physical and virtual machines. It names no role, network position or vendor. No class has this name. |
| `Host` | rejected | It names a network role. Two modules and three connectors already use it with different meanings. |
| `Server` | rejected | It names a software role. See Finding 2. |
| `ComputeNode` | rejected | It collides with the orchestration `Node` in meaning and in reading. |
| `Asset` | rejected | It names an accounting view. `AssetInstance` already exists for that view. |
| `System` | rejected | It is overloaded across the platform. |

The class lives in the core namespace as module `machine`, in `crates/medulla-core/ontology/machine-v1.ttl`.

## Decision 2: part class names

`core:Processor` is taken by a harness pipeline hook. The processor part is `core:CentralProcessor`. `infra:NetworkInterface` and `infra:GPUAccelerator` move into the core module as `core:NetworkInterface` and `core:Accelerator`. The infrastructure copies retire in the same change. A second class with the same meaning in two modules is the defect this program removes.

## Decision 3: identity key order

The key order is hardware system UUID, then hardware serial, then management controller ID, then tenant-scoped hostname.

- A system UUID survives re-imaging, renames and address changes. Some firmware reports placeholder values, so a placeholder list refuses them.
- A serial is the next stable value. It is less unique, because some vendors reuse blank or default strings. The same placeholder rule applies.
- A management controller MAC address identifies the chassis even when the OS is down. It changes when the controller board changes.
- A hostname is the weakest key. It scopes to the tenant, because two tenants may both own a host called `alpha`.

Rejected: a random UUID minted at first sight, because a rebuild from the hosts file alone yields new identities. Rejected: the hosts-file name, because the operator renames it freely.

A tier change changes the IRI. The build reports `identityTier` per machine. An operator pins a higher-tier key in the hosts file to avoid a later tier change.

## Decision 4: IRI shape

`urn:machine:<kind>:<first 32 hex digits of sha256(kind LF scope LF value)>`. A URN has no host, so a rename of any domain never touches stored data. A digest hides the raw key in logs and in the IRI. The 128-bit prefix makes a collision negligible at fleet scale.

## Decision 5: lifecycle shape

The five states come from the program decision: Commissioned, Active, Draining, Maintenance, Retired. Retired is the only terminal state. An Active machine cannot retire directly. It must drain and reach Maintenance first. This forces workload evacuation before retirement.

Evidence is a set of six booleans the build derives from probe snapshots. The engine owns the guard logic. The build derives at most one event per machine per build, so a replay produces the same single step.

Alternative rejected: a status field set by an operator. It is a flag, not a machine, and it cannot be replayed.

## Decision 6: records come from a pure function

The build is a pure function of the hosts file and a probe snapshot bundle. Timestamps enter only through the bundle, so a replay writes the same bytes. Canonical JSON with sorted keys fixes the byte form.

## Decision 7: the ingest path

Inventory records enter through the existing source ingestion method `SourceIngest`, as a `Reconcile` batch for the stream `machines`. A reconcile batch removes a machine that left the hosts file. The caller's tenant graph is the target, as for every other connector record.

## Decision 8: functions reach arbora through the wheel

The identity, lifecycle and hosts-file functions are Rust. Arbora must not copy them. The `medulla.engine` module exposes them as pure functions. A replay therefore needs no network and no engine process.

## Decision 9: connector host classes are views of a canonical machine

A connector host class rolls up as a subclass of `core:Machine`, as the roll-up rule requires. A connector record is still a separate node from the canonical machine. It points at the canonical machine with `core:observes`. The canonical machine is the node that carries `core:identityTier`. A query for machines selects on that property. This keeps one canonical node per machine when reasoning also types the connector views as machines.

Alternative rejected: give every connector record the canonical IRI as its node id. A connector that holds only a hostname derives a hostname-tier IRI, which differs from the hardware-tier IRI the build derives. The result is two machine nodes again.

## Decision 10: key anchors let a connector link without knowing the tier

A connector often holds one key, such as a hostname, and no tenant name. The canonical IRI may use a stronger key. The build therefore writes one `core:MachineKey` anchor per known key. Each anchor has a tenant-free id, because the tenant graph isolates it. Each anchor `core:identifies` the canonical machine. A connector points `core:observes` at the anchor of the key it holds. A query follows `core:identifies` to the machine.

Alternative rejected: an alias table in the engine. It stores a second identity map outside the graph and needs its own sync.

## Decision 11: the hosts file declares the fleet and the SSH inventory grants access

The hosts file lists which machines exist and which references reach them. The SSH inventory of the shell connector stays the access authority for that connector. The hosts file never replaces it. Arbora passes an address and a credential reference for each probe. The connector resolves the reference itself.

## Open point resolved: a retired flag replaces a deletion

The hosts file may mark a host `retired`. An erased entry makes the next reconcile drop the machine and its history. A flag keeps the history and drives the machine through the lifecycle first.

## Decision 12: ingest does not validate shapes; the normalizer does

`SourceIngest` carries no shape check, and none is added. The records come only from the deterministic normalizer. It refuses to produce a machine that would fail `:MachineShape`, so the guarantee sits where the record is made. A competency test asserts that the graph after ingest conforms to the shapes.

## Decision 13: each part kind has its own owner property

A pack relation is keyed by domain and property, so one property with seven ranges cannot be declared. `:hasComponent` stays as the parent. Seven sub-properties each have one range, and a record states the specific one.

## Decision 14: the canonical JSON writer is local to the record module

The workspace holds canonical JSON writers in `medulla-core` (`process_import`) and `medulla-compute-assemble` (`prompt`). Both crates depend on `medulla-source-types`, so a dependency from this layer to either would be a cycle. The decision crates and the catalog crate hold only a serde field-order encoder and a record-specific encoder. The writer in `records.rs` is the one reachable implementation of sorted-key canonical JSON at this layer. It is kept small and covered by byte-stability tests.

## Grounding

- Vocabulary entry: `crates/medulla-graph-schema-sources/src/lib.rs` (`core_specs`) registers modules `machine` and `machine-shapes` near line 1427. Rows MEDULLA-MACHINE-R001.1, MEDULLA-MACHINE-R008.
- Schema composition: `crates/medulla-server-api/src/schema_compose.rs:61` (`validate_and_compose`) loads every core spec at startup.
- Ontology files: `crates/medulla-core/ontology/machine-v1.ttl:1` and `crates/medulla-core/ontology/machine-v1.shapes.ttl:1`. Rows MEDULLA-MACHINE-R001.1 to MEDULLA-MACHINE-R004.3, MEDULLA-MACHINE-R010.
- Lifecycle mirror: `crates/medulla-core/ontology/state-machines-v1.ttl:11287` holds the `MachineLifecycle` block. Row MEDULLA-MACHINE-R005.4.
- Pattern source: `crates/medulla-mutation-types/src/capacity_lease.rs:363` (`CAPACITY_LEASE_MACHINE`) and `:514` (`apply`).
- Retired terms: `crates/medulla-h-admin-schema/src/retired_terms.rs:14` (`RETIRED_TERMS`, with `rewrite_text` and `NAMESPACE_REWRITES`); the legacy rewrite stood in `crates/medulla-h-admin-content/src/namespace_migration.rs` until `b4cce7b3b8` deleted it with the steps for stores of an earlier format. Rows MEDULLA-MACHINE-R001.2, MEDULLA-MACHINE-R003.3.
- Telemetry binding: `crates/medulla-stream/src/telemetry/binding.rs:122` (`ResolutionPolicy::standard`) and `:138` (rule `otel.host`). Row MEDULLA-MACHINE-R001.4.
- Identity: `crates/medulla-source-types-machine/src/machine/identity.rs` (`normalize_key`), `:210` (`select_key`), `:228` (`machine_iri`), `:243` (`machine_key_iri`). Rows MEDULLA-MACHINE-R002.1, MEDULLA-MACHINE-R002.2, MEDULLA-MACHINE-R002.4.
- Lifecycle: `crates/medulla-source-types-machine/src/machine/lifecycle.rs` (table), `:127` (`holds`), `:227` (`apply`), `:250` (`derive_event`). Rows MEDULLA-MACHINE-R005.1 to MEDULLA-MACHINE-R005.3.
- Hosts file: `crates/medulla-source-types-machine/src/machine/hosts.rs` (`parse_hosts_file`) and `:534` (`normalize_hosts_file`). Rows MEDULLA-MACHINE-R006.1, MEDULLA-MACHINE-R006.2.
- Records: `crates/medulla-source-types-machine/src/machine/records.rs` (`canonical_json`) and `:344` (`check_machine`). Row MEDULLA-MACHINE-R006.3.
- Ingest store path: `crates/medulla-server-graph/src/dispatch/graph_pipeline/native_routes.rs:517` and `crates/medulla-h-ingest/src/source_ingestion.rs:374` (`prepare`). Rows MEDULLA-MACHINE-R006.4, MEDULLA-MACHINE-R010.
- Python wheel: `crates/medulla-pyengine/src/lib.rs:885` (`fn engine`) and `crates/medulla-pyengine/src/machine.rs:1`. Row MEDULLA-MACHINE-R007.
- Served proofs: `tests/test_machine_inventory_ingest_served.py:418` and `tests/test_machine_wiring.py:1`. Rows MEDULLA-MACHINE-R008, MEDULLA-MACHINE-R009.
- Cross-repo consumers: ARBORA-OPS-R959.2 consumes MEDULLA-MACHINE-R007, ARBORA-OPS-R959.7 consumes MEDULLA-MACHINE-R006.4, and ARBORA-OPS-R959.13 consumes MEDULLA-MACHINE-R010. Each consumer holds the seam contract in its own repository.
- Device profile entry: `crates/medulla-source-types-machine/src/machine/` (new `profile.rs`) beside `identity.rs` and `lifecycle.rs`. The probe source is `tunnel_manager/system_intelligence.py` (`get_hardware_inventory`), owned by CONN-TUNNEL-MANAGER-DEVICE-DEPLOYMENT-R001.
- Consumer: MEDULLA-NETWORK-DESIGN-R003.1 reads the profile.
<!-- frag:MEDULLA-MACHINE-R004.4 -->
- Probe snapshot terms: `crates/medulla-core/ontology/machine-v1.ttl:68` (`:ProbeSnapshot`), `:145` (`:observes`), `:371` (`:probeKind`), `:377` (`:connector`).
- Dependencies: MEDULLA-MACHINE-R004.1, MEDULLA-MACHINE-R004.2, MEDULLA-MACHINE-R004.3.
<!-- /frag:MEDULLA-MACHINE-R004.4 -->
<!-- frag:MEDULLA-MACHINE-R012.1 -->
- Hosts parser: `crates/medulla-source-types-machine/src/machine/hosts.rs:45` (`HostEntry`), `:102` (`HostsFileRefusalReason`), `:203` (`parse_hosts_file`), `:534` (`normalize_hosts_file`), `:585` (`hosts_digest`).
- Dependencies: MEDULLA-MACHINE-R006.1, MEDULLA-MACHINE-R006.2.
<!-- /frag:MEDULLA-MACHINE-R012.1 -->
<!-- frag:MEDULLA-MACHINE-R012.2 -->
- Shape and ontology: `crates/medulla-core/ontology/machine-v1.shapes.ttl:12` (`:MachineShape`), `crates/medulla-core/ontology/machine-v1.ttl`.
- Dependencies: MEDULLA-MACHINE-R012.1, MEDULLA-MACHINE-R006.2, MEDULLA-MACHINE-R007.
- The refusal code is new here; MEDULLA-NETWORK-DESIGN-R001.2 declares the sibling `NETWORK_SHAPE_VIOLATION` in the same file.
<!-- /frag:MEDULLA-MACHINE-R012.2 -->
<!-- frag:MEDULLA-MACHINE-R012.3 -->
- Served methods: `SourceIngest` (MEDULLA-MACHINE-R006.4) and `UnifiedQuery`.
- Dependencies: MEDULLA-MACHINE-R012.2, MEDULLA-MACHINE-R009.
<!-- /frag:MEDULLA-MACHINE-R012.3 -->
<!-- frag:MEDULLA-MACHINE-R011.1 -->
- Probe snapshot parent: `crates/medulla-core/ontology/machine-v1.ttl:68`; accelerator term `:hasAccelerator` at `:119`.
- Shape style: `crates/medulla-core/ontology/machine-v1.shapes.ttl:12`.
- Dependencies: MEDULLA-MACHINE-R003.1, MEDULLA-MACHINE-R004.2.
- The code NETWORK_SHAPE_VIOLATION is owned by MEDULLA-NETWORK-DESIGN-R001.2.
<!-- /frag:MEDULLA-MACHINE-R011.1 -->
<!-- frag:MEDULLA-MACHINE-R011.2 -->
- Machine record set: `crates/medulla-source-types-machine/src/machine/records.rs` (MEDULLA-MACHINE-R006.3); identity: `crates/medulla-source-types-machine/src/machine/identity.rs` (MEDULLA-MACHINE-R002).
- Dependencies: MEDULLA-MACHINE-R011.1, MEDULLA-MACHINE-R006.4, CONN-TUNNEL-MANAGER-DEVICE-DEPLOYMENT-R001.
- Codes: new in `crates/medulla-types-contract/src/contract/server_error_code.rs` (MEDULLA-MACHINE-R011.2).
<!-- /frag:MEDULLA-MACHINE-R011.2 -->
<!-- frag:MEDULLA-MACHINE-R011.3 -->
- Profile writer: `crates/medulla-source-types-machine/src/machine/profile.rs` (new in MEDULLA-MACHINE-R011.2).
- Outbox: MEDULLA-DURABLE-KERNEL-R004; consumer MEDULLA-NETWORK-DESIGN-R003.2.
- Dependencies: MEDULLA-MACHINE-R011.2.
<!-- /frag:MEDULLA-MACHINE-R011.3 -->
<!-- frag:MEDULLA-MACHINE-R011.4 -->
- Hosts entry: `crates/medulla-source-types-machine/src/machine/hosts.rs:45` (`HostEntry`).
- Dependencies: MEDULLA-MACHINE-R011.1, MEDULLA-MACHINE-R006.1; consumer MEDULLA-NETWORK-DESIGN-R003.1.
<!-- /frag:MEDULLA-MACHINE-R011.4 -->

## Assumptions

- A-1: A reconcile batch removes every prior id absent from the new record set. Status: resolved-by-fact `crates/medulla-h-ingest/src/source_ingestion.rs:2195`. Decision: a host that leaves the hosts file leaves the graph through MEDULLA-MACHINE-R006.4.
- A-2: The tenant graph isolates a key anchor, so its id needs no tenant scope. Status: decided D-1. Decision: the anchor id has no tenant input, and the canonical hostname IRI keeps the tenant scope.
- A-3: The engine does not check shapes on `SourceIngest`. Status: resolved-by-fact `crates/medulla-h-ingest/src/source_ingestion.rs:374`. Decision: the normalizer check of `records.rs:344` and the L2 conformance test hold the guarantee.
- A-4: An operator retires a host with a flag, not by removing its entry. Status: decided D-2. Decision: the flag keeps history and drives the lifecycle to Retired first.
- A-11: A probe cannot read every device fact. Status: decided D-15. Decision: an unread fact is absent and listed, never defaulted.
- A-12: A microcontroller or a phone has no shell probe. Status: decided D-15. Decision: a declared profile carries the basis `declared`.

## Gap sweep

- crud: MEDULLA-MACHINE-R006.4
- consumers: MEDULLA-MACHINE-R007
- config: MEDULLA-MACHINE-R006.1
- docs: n/a: the spec files and the consumer seam contracts document the surface. The engine adds no guide page
- observability: MEDULLA-MACHINE-R010
- security-privacy: MEDULLA-MACHINE-R006.1
- performance: n/a: the functions are linear in one operator file. The vocabulary loads once at startup. C-9 covers budgets
- deploy: MEDULLA-MACHINE-R008
- non-goals: n/a: the engine runs no probe and stores no credential; the consumer owns probing and access
- crud: MEDULLA-MACHINE-R011.1
- consumers: MEDULLA-MACHINE-R011.1
- config: n/a: the profile has no knob
- docs: n/a: the spec documents the change
- observability: n/a: no new trace event beyond the rows
- security-privacy: MEDULLA-MACHINE-R011.1
- performance: MEDULLA-MACHINE-R011.1
- deploy: n/a: no deployment change
- non-goals: n/a: other owners file their parts

## Contradictions

- same-repo: C-1, C-2, C-3, C-4, C-5, C-6, C-7, C-8
- cross-repo-index: none found; the three consumer rows ARBORA-OPS-R959.2, ARBORA-OPS-R959.7 and ARBORA-OPS-R959.13 match the provider rows they name
- constitution: C-9
- ecosystem-boundaries: none found; medulla owns the records, identity and lifecycle decisions, and the consumer only calls them
- C-1: MEDULLA-MACHINE-R002.3 says the shapes validate every `SourceIngest` write, while MEDULLA-MACHINE-R006.4 says `SourceIngest` does not validate shapes. Resolution: decided D-3.
- C-2: MEDULLA-MACHINE-R007 names seven functions, while `crates/medulla-pyengine/src/lib.rs:885` registers fourteen. Resolution: decided D-4.
- C-3: MEDULLA-MACHINE-R009 asks its question through `UnifiedQuery`, while the served test reads through `Sparql` (`tests/test_machine_inventory_ingest_served.py:7`). Resolution: decided D-5.
- C-4: MEDULLA-MACHINE-R010 says the newest observation answers the machine read, while only the test computes it (`tests/test_machine_inventory_ingest_served.py:546`). Resolution: decided D-5.
- C-5: MEDULLA-MACHINE-R006.2 says host names lower-case, while `crates/medulla-source-types-machine/src/machine/hosts.rs` refuses an invalid name with `bad_name`. Resolution: decided D-5.
- C-6: MEDULLA-MACHINE-R005.4 asks for event individuals with comments, while `crates/medulla-core/ontology/state-machines-v1.ttl:11341` carries labels only. Resolution: decided D-5.
- C-7: MEDULLA-MACHINE-R004.2 lets `:observes` name a machine, while `crates/medulla-core/ontology/machine-v1.shapes.ttl:63` also fixes the probe kinds and requires a `:Machine` target. Resolution: resolved `crates/medulla-core/ontology/machine-v1.shapes.ttl:63` is stricter than the row and keeps its meaning.
- C-8: Seven rows cited stale lines and names, for example `schema_sources.rs:1003`, `lib.rs:787` and `compose_schema`. Resolution: resolved by row edits. MEDULLA-MACHINE-R001.1, MEDULLA-MACHINE-R001.2, MEDULLA-MACHINE-R001.3 and MEDULLA-MACHINE-R001.4 now cite the real lines. MEDULLA-MACHINE-R005.4, MEDULLA-MACHINE-R007 and MEDULLA-MACHINE-R008 also cite them.
- C-9: Constitution article R-III asks each row for a latency budget, a memory budget and a benchmark. No row of this spec states them. Resolution: decided D-6.
- same-repo: none found
- cross-repo-index: none found
- constitution: none found
- ecosystem-boundaries: none found. The machine facts are Medulla's and the probe is the connector's
- C-11: R004.2 says a probe snapshot is an observation, and a profile is derived from one. Resolution: decided D-15. The profile is a child class of the snapshot class.

## Decisions

- D-1: The key anchor id has no tenant scope, because the tenant graph isolates the anchor (Decision 10 above).
- D-2: A retired flag replaces a deletion (the open point resolved above).
- D-3: Decision 12 governs. `SourceIngest` stays without a shape check. MEDULLA-MACHINE-R002.3 keeps its shape, and the normalizer plus the L2 conformance test enforce it at ingest.
- D-4: MEDULLA-MACHINE-R007 keeps its seven functions as the contract the consumer uses. The seven extra wrappers expose functions of MEDULLA-MACHINE-R006.2 and MEDULLA-MACHINE-R006.3. A later row edit names them; nothing is removed.
- D-5: Each row keeps its specified target. Its clauses state the current code. The row is not delivered until the code meets the target.
- D-6: This readiness pass adds no budget numbers, because no benchmark measures them yet. The next change to a row's code adds its budgets and names its benchmark.
- D-7: The `EntityClass::Host` rename changes the wire tag from `host` to `machine`. The enum serializes in snake case (`crates/medulla-stream/src/telemetry/binding.rs:30`). The code already holds `EntityClass::Machine` and no alias for `host`. A payload that names `host` no longer reads. The change is a hard cutover, as MEDULLA-MACHINE-R001 says no alias remains. MEDULLA-MACHINE-R001.4 states the wire change.

## Alternatives

- A random UUID minted at first sight. Rejected: a rebuild from the hosts file alone yields new identities.
- An alias table in the engine. Rejected: it stores a second identity map outside the graph.
- A shape check inside `SourceIngest`. Rejected: Decision 12 keeps the guarantee where the record is made.
- A status field set by an operator. Rejected: it is a flag, not a machine, and it cannot be replayed.
- One property `:hasComponent` with seven ranges. Rejected: a pack relation needs one range per property.
- A profile as a free-form property bag on `:Machine`. Rejected: shapes and basis per fact need a typed fact.
- A second device class outside the machine vocabulary. Rejected: one concept has one owner.

## Review

- Author: spec-readiness author agent MBO
- Reviewer: spec-readiness reviewer agent MBO-R
- R-1: MEDULLA-MACHINE-R001.4 did not state the wire change of the rename, and it cited the doc comment at line 37. The code serializes `EntityClass::Machine` as `machine` with no `host` alias, and the comment sits at `binding.rs:36`. Closed by: MEDULLA-MACHINE-R001.4
- R-2: A-1 cited `source_ingestion.rs:1812`, which is the empty-reconcile scope check. The tombstone of absent ids is `reconcile_authoritative_entities` at `:2195`. Closed by: MEDULLA-MACHINE-R006.4
- R-3: MEDULLA-MACHINE-R006.1 named a YAML library and a serialization library in prose. The row now states the capability. Closed by: MEDULLA-MACHINE-R006.1
- R-8: MEDULLA-MACHINE-R002.2 named a hash library in prose. The row now names the SHA-256 capability. Closed by: MEDULLA-MACHINE-R002.2
- R-4: The rows of the ingest path missed a reachable refusal. A resubmitted batch under the same id with changed content refuses `SOURCE_INGESTION_REPLAY_CONFLICT` (`source_ingestion.rs:4539`). Closed by: MEDULLA-MACHINE-R006.4
- R-5: MEDULLA-MACHINE-R010 shares that ingest path and missed the same refusal. Closed by: MEDULLA-MACHINE-R010
- R-6: The Outcome of MEDULLA-MACHINE-R006.3 used the hedge `would`. Closed by: MEDULLA-MACHINE-R006.3
- R-9: One migration sentence of MEDULLA-MACHINE-R001.2 ran past 20 words. Closed by: MEDULLA-MACHINE-R001.2
- R-10: The Outcome of MEDULLA-MACHINE-R005.3 ran past 20 words. Closed by: MEDULLA-MACHINE-R005.3
- R-7: Code truth sampled for 14 rows, every Refuses code and every grounding line. The codes `MIGRATION_REFUSED`, `NAMESPACE_MIGRATION_POLICY_UNBOOTSTRAPPED`, `HOSTS_FILE_INVALID` and `TRANSITION_REFUSED` are real and reachable. Closed by: MEDULLA-MACHINE-R005.3
- R-11: A defaulted fact can pass for a probed one. Closed by: MEDULLA-MACHINE-R011.2

## Decision 15: the device profile is a child of the probe snapshot

- D-15: The profile reuses `:ProbeSnapshot`. Each fact has a basis of `measured`, `probed` or `declared`. A probe never defaults a fact.
