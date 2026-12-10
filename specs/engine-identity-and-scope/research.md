# MEDULLA-IDENTITY — Research

## Background actors: classification (MEDULLA-IDENTITY-R760, R761)

This table is the inventory behind the rows `MEDULLA-IDENTITY-R760` to `MEDULLA-IDENTITY-R762` and `MEDULLA-PLACEMENT-R790`. It lists every place where the engine acts without a request in hand. Line numbers are on the revision where the spec landed. A mint site is a call of `VerifiedRequestContext::authenticated_fixed_service_actor` or a `ServiceGraphGrant`.

Today there are fifteen fixed service actors, two of them registered as `System` by the commons reconcile and the steward delegate (both removed by `MEDULLA-IDENTITY-R760`), one registered through `ServiceGraphGrant` per graph, and the rest unregistered. Three actors carry `kg:admin`. The classification names the originator each job must act as. A cause is an originator when a verified principal's action started the work. Housekeeping has no such principal.

### Originator-caused actors

| Actor | Class | Originator | Scopes the job needs | Current mint site |
|---|---|---|---|---|
| Schedule tick (`service:scheduler`) | Originator-caused | The schedule owner, the `_owner` of the `Schedule` node | `work:submit`, `analytics:submit`, `node:write` | `crates/medulla-h-jobs/src/jobs/schedule_tick.rs:678`, grant at `:666`; owner substitution already exists at `crates/medulla-h-jobs/src/jobs/submit.rs:62-80` |
| Paper intake registration | Originator-caused | The owner recorded on the `paper_intake` schedule, the operator who configured `paper_intake.interval` | `node:read`, `node:write` on the commons graph | `crates/medulla-server/src/paper_intake_schedule.rs:68` through `commons_reconcile.rs:80` |
| Downtime scheduler (leases and submits downtime jobs) | Originator-caused | The principal that submitted each downtime job; the tick only leases | `analytics:submit` | `crates/medulla-server/src/downtime.rs` called from `src/main.rs:2087`; no actor is minted today |
| Planner promotion (`engine:planner-evolution`) | Originator-caused | The principal that enabled the planner policy evolution (owner of the `planner` knob set evaluation) | The policy-evolution scopes of `PLANNER_SCOPES` | `crates/medulla-server/src/planner_promotion.rs:269` |
| Repository enrichment worker (`service:repository-enrichment-v1`) | Originator-caused | The principal that registered the repository source whose snapshot the lease names | `work:submit`, `repository:enrichment:submit` | `crates/medulla-h-ingest-repository/src/repository_enrichment_worker.rs:237`, grant `repository_enrichment_worker/grant.rs:21` |
| Repository enrich index follow-on | Originator-caused | The same source registrant | `graph:write`, `ingest:write`, `repository:enrich:commit` | `crates/medulla-h-ingest-repository/src/repository_index/enrich.rs:882`, grant `:872` |
| Connector-pack projection (`connector-pack-projection`) | Originator-caused | The principal that imported the pack, named on the import outbox row | `kg:read`, `kg:write` on the `pack__<connector>` graph | `crates/medulla-h-admin/src/connector_pack_projection.rs:662`, grant `connector_pack_projection/grant.rs:36` |
| Agent Library projection (`agent-library-projection`) | Originator-caused | The principal that published or retired the entry, named on the outbox row | `ingest:write`, `ingest:read` | `crates/medulla-h-admin-agent-library/src/agent_library_projection.rs:715`, grant `:552` |
| Attached poll (`attached-poll`) | Originator-caused | The principal that attached the source; foreign sources are keyed by owner and name (`crates/medulla-server-ops/src/api/query_txn/foreign_catalog.rs:13`) | `ingest:write`, `ingest:read` | `crates/medulla-server/src/attached_poll.rs:189`, grant `:264`; sweep `src/main.rs:2005` |
| Impact watch (`impact-watch`) | Originator-caused | The writer of the `ImpactWatch` node, its `_owner_id` | `mining:write` | `crates/medulla-server-cdc/src/impact_watch.rs:285`, grant `impact_watch/grant.rs:11` |
| Memory snapshot consumer (`engine:memory-snapshot`) | Originator-caused | The owner of the synced document, named in the `memory_snapshot_synced` intent | `memory:write` | `crates/medulla-server/src/memory_snapshot_consumer.rs:156` |
| Bundle import recovery | Originator-caused | The principal recorded on the `BundleImport` record | `kg:write` on the import's graphs | `crates/medulla-h-jobs-executor-quality/src/bundle_import_recovery.rs:55`, grant `:42`; it carries `graph:admin` today |
| Delivery recovery (`engine:delivery-recovery`) | Originator-caused | The principal that sent the delivery whose assignment lost its lease | `delivery:write` (the scope its recovery path checks, today `kg:admin`) | `crates/medulla-server/src/delivery_recovery.rs:32` |
| Bundle import recovery | Originator-caused | The principal recorded on the `BundleImport` record | `kg:write` on the import's graphs | `crates/medulla-h-jobs-executor-quality/src/bundle_import_recovery.rs:55`, grant `:42`; it carries `graph:admin` today |
| Delivery recovery (`engine:delivery-recovery`) | Originator-caused | The principal that sent the delivery whose assignment lost its lease | `node:write` for the recovery commit — it is a `BatchUpdate`, whose ledger row requires `node:write` — and `lane:read` for the lane-lease status read, the served `DevelopmentLaneStatus`'s own ledger row; the engine's scope registry has no `delivery:write` scope (the former `delivery:write` cell mis-recorded the scope, corrected to engine reality) | `crates/medulla-server/src/delivery_recovery.rs` |
| Lineage drain (`lineage-drain`) | Originator-caused | The principal that requested the lake materialize, compact or delete run | `ingest:write` on the lineage graph | `crates/medulla-server-lake/src/lake/lineage.rs:325`, grant `:309` |
| Semantic stage worker (R756 stages S1 to S5) | Originator-caused | The principal whose write made the source dirty, captured on the outbox intent | The stage scopes of the S1 to S5 wire methods | `crates/medulla-semantic-index-service/src/s6_worker.rs` (only S6 runs in the engine today); wakeup identity tenant is `__shard__` |

### Housekeeping actors

Each has no originator. They run under the one engine maintenance principal (`MEDULLA-IDENTITY-R760.3`). Their rights stop at engine-internal and derived stores.

| Actor | Class | What it touches | Current mint site |
|---|---|---|---|
| Observability RUM retention sweep | Housekeeping | The RUM store (derived) | none; `src/main.rs:902` |
| Trace persist sweep | Housekeeping | The trace store (derived) | none; `src/main.rs:983` |
| Lake materialize sweep | Housekeeping | Lake tables (derived from the series store) | none; `src/main.rs:1117` |
| SQL ANN generation sweep | Housekeeping | Index generations (derived) | none; `src/main.rs:1821` |
| Memory cap sweep | Housekeeping | Evicts resident cache entries, never stored rows | none; `src/main.rs:1902` |
| Budget enforcer | Housekeeping | Per-tenant memory accounting (derived) | none; `src/main.rs:1930` |
| Cold offload sweep | Housekeeping | Moves resident data to cold storage without changing it | none; `src/main.rs:1958` |
| Server registry reap | Housekeeping | The engine's own server registry rows in the commons graph | none; `src/main.rs:1995` |
| Capacity lease sweep | Housekeeping | Capacity ledger (engine-internal) | none; `src/main.rs:2074` |
| Provenance anchor sweep | Housekeeping | The provenance anchor chain (derived) | none; `src/main.rs:2115` |
| Storage scrub | Housekeeping | Reads and verifies stores; repairs nothing | none; `src/main.rs:2128` |
| Transaction TTL sweep | Housekeeping | Expired open transactions (engine-internal) | none; `src/main.rs:2141` |

### Corrections to the starting classification

| Actor | Correction |
|---|---|
| Retention cleanup (`engine:retention-cleanup`) | It removes aged user nodes by an operator policy, so it is not housekeeping and a maintenance principal must not do it. The originator is the operator who installed the policy: `RetentionPolicy` carries the installer's `principal` and the sweep runs each step under that principal's captured record holding the row's scope set (`retention:run`), `engine:retention-cleanup` riding as the acting host; a policy that names no installer refuses with `RETENTION_CLEANUP_NO_ORIGINATOR`. Sweep `src/main.rs:2036`. |
| Sealed record expiry | It removes expired sealed user records by the retention policy, so the same rule applies: the originator is the operator who installed the sealed retention policy, named at install by `MEDULLA_SEALED_RETENTION_INSTALLER`. The sweep commits each retirement through the native WorkItem kernel as that operator — the commit's caller is the originator and the tombstone's `retired_by` carries the originator's fingerprint — and the anonymous engine runs the sweep under its own local identity; a secured engine whose install names no operator refuses with `SEALED_RETENTION_NO_ORIGINATOR`, never a standing service actor. The row's scope set is `record:retire`, the served `RetireSealedRecord`'s own scope. Sweep `src/main.rs:2024`. |
| Namespace migration (`service:namespace-migration`) | A migration is engine core work, not an operator action: it runs as `engine-root`, the one System identity of migrations. Mint site `crates/medulla-h-admin-agent-library/src/namespace_migration.rs:882`, grant `:914`. |
| Commons reconcile | Removed. A commons share keeps no copy, so nothing needs reconciling (`MEDULLA-IDENTITY-R023.13.7`). Mint site `crates/medulla-server/src/commons_reconcile.rs:80`. |
| Product steward delegate | Removed. The steward's own verified context does the read and the approval write under a row rule (`MEDULLA-IDENTITY-R760.2`). Mint site `crates/medulla-server-router/src/dispatch/router/data_product.rs:396`. |
| Lineage drain | It writes a derived lineage graph, but each event names a requested run. It stays originator-caused so the run's requester is on the lineage record. |

### Request surfaces that mint a fixed actor

These are not background actors. A shared credential (a SigV4 key pair, a bearer secret, a platform JWT) authenticates the call, and the engine maps it to one fixed service identity. Removing `authenticated_fixed_service_actor` (`MEDULLA-IDENTITY-R762`) needs a per-credential principal for each, and that principal is the registrant of the credential.

| Surface | Mint site |
|---|---|
| S3-compatible REST, key-value cache HTTP, SPARQL HTTP graph store and SPARQL HTTP | `crates/medulla-server-auth/src/auth.rs:88` through `mint_fixed_service_carrier` (callers `crates/medulla-wire-msg/src/s3/mod.rs:993`, `crates/medulla-wire-msg/src/kvcache_http/mod.rs:882`, `crates/medulla-server-blob/src/sparql_http.rs:368`, `crates/medulla-server-blob/src/sparql_http/graph_store.rs:57`) |
| Replication slot service of the Postgres wire listener | `crates/medulla-wire-core/src/wire/mod.rs:1845`, caller `crates/medulla-wire/src/pgwire/replication.rs:450` |

## Existing parts the design reuses

- The scheduler already submits a fired window on behalf of the schedule owner (`crates/medulla-h-jobs/src/jobs/submit.rs:62-80`). The job record already stores the owning tenant and actor (`JobPolicy` in `crates/medulla-jobs/src/model.rs`). The design widens this from the scheduler alone to every job.
- A verified agent-run delegation already makes a context act as the delegation's principal with the signing host recorded (`VerifiedRequestContext::acting_under_delegation`, `crates/medulla-server-api-knob-config/src/authority_context.rs`). The execution context of a job uses the same shape: the originator's scopes, with the runner recorded as the acting host.
- `RbacAdmin` already refuses to change a share except as owner or `kg:admin`; the job runner re-check uses the same current-grant reads.

## Decisions

- A commons share is the node's own `_shared_scope = commons`. The copy in the commons graph had no reader (a search of the tree found none), the visibility rule already reads the source node's keys, and the copy made two writes that could diverge. Removing it removes the divergence and the sweep.
- The steward rule belongs in the row filter, not in a service identity. The filter already decides what a caller sees, and the stewardship store already names who stewards which dataset.
- Write-time row rules do not exist for node writes: a caller with graph write access can compare-and-set a node it cannot read. The steward rule limits only what a steward's elevated visibility allows. A general write-time row rule is out of scope and recorded as an open gap.

## Write-time row checks (MEDULLA-IDENTITY-R760.5)

Evidence on the revision where the spec landed.

| Write path | Row check today |
|---|---|
| `CompareAndSetNodeFields`, `AddNode`, `CreateNodeIfAbsent`, `RemoveNode`, `BatchUpdate` through `commit_prepare` | None. `crates/medulla-server-mutation/src/mutation/commit_entry.rs:50-60` calls `check_graph_access` at the write level only; `:67` and `:76` judge sealed rows and sameAs edges, not visibility. |
| The durable row applier | Judges sealed rows again in the write transaction (`crates/medulla-store/src/redb_store/sealed_rows.rs:44`); no visibility rule. |
| Reads | `can_see_node` and `filter_view` in `crates/medulla-isolation/src/isolation/access_policy.rs`. |

A principal with graph write can therefore change or remove a node it cannot read. The single function `node_writes` (`crates/medulla-kernel/src/sealed_guard.rs:81`) already lists the node rows a generic write touches, so one guard beside the sealed guard covers the five generic writers. Typed methods that write nodes by another route are the residual; they are found by searching for callers of the store write that do not pass `commit_prepare`.

## Nodes that confer authority (MEDULLA-IDENTITY-R760.4)

- `cat:StewardshipAssignment` (constant `ASSIGNMENT_LABEL`): a steward row rule reads it as access, so a forged one is an escalation.
- The row keys `_owner_id`, `_shared_scope` and `_grants`: `row_visibility` (`crates/medulla-graph-core/src/rls.rs`) reads them, so writing one is writing access.
- Owner-bearing records read as authority by background jobs (a `Schedule`, an `ImpactWatch`, a `BundleImport`): their owner key is the originator of `MEDULLA-IDENTITY-R761.1`, so it is guarded as `_owner_id` is.
- Roles, grants, delegations and tenant links live in the policy and identity stores, not as graph nodes, so no node class carries them.

## Review

- Author: the medulla-split spec pass (the crate-split path and readiness edits)
- Reviewer: independent-review-split-A
- R-1: R003.7 claimed the served mode transition converts an anonymous store. The served transition refuses that move with `MODE_TRANSITION_FORBIDDEN`, so the Trigger names only the offline command. Closed by: MEDULLA-IDENTITY-R003.7
- R-2: R003.7 cited `medulla_core::persist_lock::acquire`, which moved to `medulla_core_lifecycle`, and a stale `identity_store_admin.rs` line. Closed by: MEDULLA-IDENTITY-R003.7
- R-3: R734 listed `IDENTITY_TOKEN_SPENT` while its Trigger covered only the issue. The Trigger and Outcome now include the single redemption. Closed by: MEDULLA-IDENTITY-R734
- R-4: R741 omitted `IDENTITY_UNSTAMPED`, which `enroll_totp`, `accept_step` and `provisioning` return. Closed by: MEDULLA-IDENTITY-R741
- R-5: Seven Trigger or Outcome sentences exceeded 20 words (R003.7, R730, R732, R733, R735, R742, R744) and are shortened. Closed by: MEDULLA-IDENTITY-R730
- R-6: Every cited path, symbol, refusal code and bound test of the thirteen changed rows exists. The migration `n/a` cells hold, since each new store field is `serde(default)`. Closed by: MEDULLA-IDENTITY-R750
