# MEDULLA-IDENTITY — Research

## Background actors: classification (MEDULLA-IDENTITY-R760, R761)

This table is the inventory behind the rows `MEDULLA-IDENTITY-R760` to `MEDULLA-IDENTITY-R762` and `MEDULLA-PLACEMENT-R790`. It lists every place where the engine acts without a request in hand. Line numbers are on the revision where the spec landed. A mint site is a call of `VerifiedRequestContext::authenticated_fixed_service_actor` or a `ServiceGraphGrant`.

Today there are fifteen fixed service actors, two of them registered as `System` by the commons reconcile and the steward delegate (both removed by `MEDULLA-IDENTITY-R760`), one registered through `ServiceGraphGrant` per graph, and the rest unregistered. Three actors carry `kg:admin`. The classification names the originator each job must act as. A cause is an originator when a verified principal's action started the work. Housekeeping has no such principal.

### Originator-caused actors

| Actor | Class | Originator | Scopes the job needs | Current mint site |
|---|---|---|---|---|
| Schedule tick (`service:scheduler`) | Originator-caused | The schedule owner, the `_owner` of the `Schedule` node | `work:submit`, `jobs:write`, `node:write` | `crates/medulla-h-jobs/src/jobs/schedule_tick.rs:678`, grant at `:666`; owner substitution already exists at `crates/medulla-h-jobs/src/jobs/submit.rs:62-80` |
| Dashboard purge (schedule tick, `service:scheduler`) | Originator-caused (open) | Proposed: the dashboard's owner, the `_owner_id` of the `DashboardAsset` node. Today the purge commits as `service:scheduler`, and the row rule hides the owner's node from it (`node 'dashboard:<id>' does not exist`). Open: one job per owner, or one per graph under a system principal the row rule grants. Under `MEDULLA-PLACEMENT-R790.3` | `node:write` on the dashboard's graph | `crates/medulla-h-jobs/src/jobs/schedule_tick.rs::purge_due_dashboards`; `MEDULLA-TYPED-PACKS-R109.2` names only the tick |
| Paper intake registration | Originator-caused | The owner recorded on the `paper_intake` schedule, the operator who configured `paper_intake.interval` | `node:read`, `node:write` on the commons graph | `crates/medulla-server/src/paper_intake_schedule.rs:68` through `commons_reconcile.rs:80` |
| Downtime scheduler (leases and submits downtime jobs) | Originator-caused | The principal that submitted each downtime job; the tick only leases | `analytics:submit` | `crates/medulla-server/src/downtime.rs` called from `src/main.rs:2087`; no actor is minted today |
| Planner promotion (`engine:planner-evolution`) | Originator-caused | The principal that enabled the planner policy evolution (owner of the `planner` knob set evaluation) | The policy-evolution scopes of `PLANNER_SCOPES` | `crates/medulla-server/src/planner_promotion.rs:269` |
| Repository enrichment worker (`service:repository-enrichment-v1`) | Originator-caused | The principal that registered the repository source whose snapshot the lease names | `work:submit`, `repository:enrichment:submit` | `crates/medulla-h-ingest-repository/src/repository_enrichment_worker.rs:237`, grant `repository_enrichment_worker/grant.rs:21` |
| Repository enrich index follow-on | Originator-caused | The same source registrant | `graph:write`, `ingest:write`, `repository:enrich:commit` | `crates/medulla-h-ingest-repository/src/repository_index/enrich.rs:882`, grant `:872` |
| Connector-pack projection (`connector-pack-projection`) | Originator-caused | The principal that imported the pack, named on the import outbox row | `kg:read`, `kg:write` on the `pack__<connector>` graph | `crates/medulla-h-admin/src/connector_pack_projection.rs:662`, grant `connector_pack_projection/grant.rs:36` |
| Agent Library projection (`agent-library-projection`) | Originator-caused | The principal that published or retired the entry, named on the outbox row | `ingest:write`, `ingest:read` | `crates/medulla-h-admin-content/src/agent_library_projection.rs:715`, grant `:552` |
| Native-component projection (`native-component-projection`) | Originator-caused | The principal that published the component revision, named by persistence id on the outbox event and resolved to its registered agent id | `kg:read`, `kg:write` on the tenant's `component__<digest>` graph | `crates/medulla-h-admin/src/connector_pack_projection/worker/native.rs`, scopes `NATIVE_COMPONENT_PROJECTION_SCOPES` |
| Attached poll (`attached-poll`) | Originator-caused | The principal that attached the source; foreign sources are keyed by owner and name (`crates/medulla-server-ops/src/api/query_txn/foreign_catalog.rs:13`) | `ingest:write`, `ingest:read` | `crates/medulla-server/src/attached_poll.rs:189`, grant `:264`; sweep `src/main.rs:2005` |
| Impact watch (`impact-watch`) | Originator-caused | The writer of the `ImpactWatch` node, its `_owner_id`, which is written for a `System` writer too; without sign-in the `tenant` of the node names the tenant it acts in | `mining:write` | `crates/medulla-server-cdc/src/impact_watch.rs:285`, grant `impact_watch/grant.rs:11` |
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
| Namespace migration (`service:namespace-migration`) | A migration is engine core work, not an operator action: it runs as `engine-root`, the one System identity of migrations. The mint site `crates/medulla-h-admin-content/src/namespace_migration.rs:882` and the grant `:914` are gone with that file, deleted in `b4cce7b3b8`: the steps for stores of an earlier format are gone, such a store is refused by its format number (MEDULLA-DURABLE-KERNEL-R070.7), and no code names the identity any more. What remains of the namespace work is the search for retired addresses, which runs once after a graph shard upgrade marks the data directory (`1a2bffe330`, `crates/medulla-core-lifecycle/src/content_upgrade.rs`). |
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


## Write-time row checks (MEDULLA-IDENTITY-R760.5)

Every write of the commit gateway takes one of four ways, chosen by the rows `Method::rows` states:

| Rows of the method | Methods | How they are judged |
|---|---|---|
| Known beforehand | the point writes on nodes, edges and embeddings, `Batch` of them, `BatchUpdate` | One by one on the live graph; no copy of the graph. |
| Ids given, more rows follow | `EvictBelow`, `Maintain`, `AppendStep`, `Reparent`, `AddSceneObject`, `StartTrajectory` | The given ids one by one, the rest by the staged row difference. |
| Picked by the engine | `ClaimNext`, also inside `Batch` | The pick passes over the rows the caller may not read. |
| Read by a query or over the whole graph | statements, imports, sweeps, derivations, `CreateSummaryNode`, `Consolidate`, a write-back of mining or learning | The method runs on a copy that holds the rows of its caller (`MEDULLA-IDENTITY-R760.9`). |

A summary and a consolidation need the copy because the id of the new node is derived from the ids of its children: replacing a hidden child would change that id and so tell of it.

A method that keeps records of the engine (`RowsOf::EngineRecords`) runs on the complete image under its own rule. Its staged row difference may change rows without an owner, and rows with an owner by the ordinary rule. Typed methods that do not pass `commit_prepare` keep the rule of their own store (D-9).

A write right per row does not exist: `_shared_scope` and `_grants` open reading, and the write right on the graph then admits the change.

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
## Grounding

- Entry point: `crates/medulla-server-router/src/dispatch/router/identity_access.rs:10` (`dispatch_identity_and_access_methods`) serves `Method::Identity`, `Method::RbacAdmin` and the identity reads.
- Trust list: `crates/medulla-server-api-knob-config/src/oidc.rs` (`IssuerTrustList`) holds the ordered issuers of `MEDULLA-IDENTITY-R001`. Admission still reads `JwtValidator::from_env_primary` at `crates/medulla-server-api-knob-config/src/oidc.rs`.
- Anonymous mode: `crates/medulla-server-api/src/anonymous.rs:92` (`request_authority`) binds the fixed anonymous authority of `MEDULLA-IDENTITY-R003.1`.
- Sandbox admission: `crates/medulla-server-router-arms-request-boundary/src/dispatch/request_boundary.rs` (`admit_sandbox_agent`) serves `MEDULLA-IDENTITY-R003.9`.
- Identity store writes: `crates/medulla-isolation/src/isolation/identity_store_admin.rs:107` (`try_apply_identity`) applies every identity operation in one save.
- Mode transition: `crates/medulla-identity-core-types-store/src/store/modes.rs` (`transition`) owns the epoch compare-and-set of `MEDULLA-IDENTITY-R003.4`.
- Offline conversion: `crates/medulla-server/src/identity_mode_offline.rs:70` (`set_local`) serves `MEDULLA-IDENTITY-R003.7`.
- Read scope: `crates/medulla-server-api-knob-config/src/read_scope.rs` (`scope_view`) and `crates/medulla-server-api-knob-config/src/read_scope.rs` (`UnitReads`) are the read chokepoints of `MEDULLA-IDENTITY-R023.3` and `MEDULLA-IDENTITY-R023.4`.
- Unit visibility: `crates/medulla-identity-core-types-relations/src/segment.rs` (`visible_units`). Row MEDULLA-IDENTITY-R023.2 owns it.
- Read audit: `crates/medulla-server-api-knob-config/src/knob_config.rs` declares `identity.read_audit_queue_depth` of `MEDULLA-IDENTITY-R610.5`.
- Operation audit: `crates/medulla-store/src/redb_store/operation_audit.rs:442` (`operation_audit_list`) serves `MEDULLA-IDENTITY-R023.14`.
- Delegation: `crates/medulla-server-api-knob-config/src/authority_context.rs` (`acting_under_delegation`) and `crates/medulla-server-router-arms-request-boundary/src/dispatch/request_boundary/authorization.rs` (`check_agent_run_delegation`). Row MEDULLA-IDENTITY-R742 owns it.
- Fixed service actors: `crates/medulla-server-api-knob-config/src/authority_context.rs` (`authenticated_fixed_service_actor`) is the mint site `MEDULLA-IDENTITY-R762` removes.
- Row visibility: `crates/medulla-isolation/src/isolation/access_policy.rs:274` (`can_see_node`).
- Row write guard: `crates/medulla-server-mutation/src/mutation/row_write_guard.rs:22` (`refuse_row_writes`) of `MEDULLA-IDENTITY-R760.5`.
- Job authority: `crates/medulla-h-jobs-executor-quality/src/jobs/executor_claim.rs` calls `job_authority::gate` for `MEDULLA-IDENTITY-R761.1`.
- Cross-repo rows: `ARBORA-IDENTITY-R004.10.1` consumes `MEDULLA-IDENTITY-R003.9`, and `ARBORA-IDENTITY-R014.1` calls the served transition of `MEDULLA-IDENTITY-R003.7`.
- Tenant graph type: `crates/medulla-protocol-types-result-contract/src/support_04.rs:30` (`GraphType` holds Agent, Team, Global and Commons; no Tenant variant).
- Graph registry owner: `crates/medulla-core/src/registry.rs:56` (the entry `owner` field) and `:632` (`create_graph_with_incarnation`), served from `crates/medulla-server-router-arms/src/dispatch/router/lifecycle.rs:165` (`create_graph`), whose post-create P0 grant block at `:375` calls `provision_created_tenant_access` and only `tracing::warn!`s its failure.
- Name parser one: `crates/medulla-identity-core-types-relations/src/tenancy.rs:147` (`graph_tenant` strips the `tenant__` prefix; `tenant_graph` builds it at `:142`); the consumers `crates/medulla-server-api-knob-config/src/read_scope.rs:329` (`tenant_admits`) and `crates/medulla-server-api-knob-config/src/carrier.rs:445` (`tenant_reach_scopes`).
- Name parser two: `crates/medulla-isolation/src/isolation.rs:158` (`tenant_slug_from_graph_name` expects `tenant__<slug>__<base>`), used by `IsolationLayer::provision_tenant_graph_access` at `crates/medulla-isolation/src/isolation/policy_admin.rs:74`.
- Creation-time provisioning: `crates/medulla-identity-core-types-store/src/store/tenant.rs:21` (`provision_tenant_graph_access`, creator-only), `:36` (`provision_exact_graph_access`, the exception writer that stays) and `:113` (`tenant_role_id`).
- Access chokepoint: `crates/medulla-server-graph/src/dispatch/graph_pipeline/graph_access.rs:209` (`check_graph_op_access`, `GraphEntryFacts` at `:183`) over `IsolationLayer::check_access` and `access_basis` at `crates/medulla-isolation/src/isolation/access_policy.rs:100` and `:122`.
- Service graph grants: `crates/medulla-server-api-knob-config/src/service_grant.rs:21` (`ServiceGraphGrant`), used by the CDC impact watch, the namespace migration, the agent library projection, the schedule tick and the lake lineage — the writers `MEDULLA-IDENTITY-R762` and `MEDULLA-IDENTITY-R765.4` remove.
- Tenant tree: `crates/medulla-identity-core-types-relations/src/tenancy.rs:151` (`TenantTree` links and shares) and `:189` (`accessible_graphs`: own graph, sharing ancestors and commons).
- Upgrade machinery: `crates/medulla-storage/src/owner/offline_upgrade.rs:157` (`OFFLINE_STORE_UPGRADES`), `crates/medulla-persistence-ops/src/store_upgrade/auto_migrate.rs:145` (`migrate_on_open`) and `crates/medulla-persistence-ops/src/store_upgrade.rs` (`store-upgrade apply`).
<!-- frag:MEDULLA-IDENTITY-R764.1 -->
- The enforced chokepoint is `crates/medulla-server-router/src/dispatch/router.rs:298` and the proved property is `eid/tenant_non_interference` (row MEDULLA-IDENTITY-R764.1).
<!-- /frag:MEDULLA-IDENTITY-R764.1 -->
<!-- frag:MEDULLA-IDENTITY-R764.2 -->
- The enforced chokepoint is `crates/medulla-server-router/src/dispatch/router.rs:298` and the proved property is `eid/policy_evaluation_is_total` (row MEDULLA-IDENTITY-R764.2).
<!-- /frag:MEDULLA-IDENTITY-R764.2 -->
<!-- frag:MEDULLA-IDENTITY-R764.3 -->
- The enforced chokepoint is `crates/medulla-server-router/src/dispatch/router.rs:298` and the proved property is `eid/single_dispatch_chokepoint` (row MEDULLA-IDENTITY-R764.3).
<!-- /frag:MEDULLA-IDENTITY-R764.3 -->
<!-- frag:MEDULLA-IDENTITY-R760.7 -->
- The gate is `crates/medulla-server-api-knob-config/src/carrier.rs:757`, the bulk twin is `crates/medulla-isolation/src/isolation/access_policy.rs:387` and the steward scan is `crates/medulla-isolation/src/isolation/steward_rows.rs:39` (row MEDULLA-IDENTITY-R760.7).
- The point-read caller is `crates/medulla-h-graph/src/graph_ops/nodes.rs:172` (row MEDULLA-IDENTITY-R760.7).
<!-- /frag:MEDULLA-IDENTITY-R760.7 -->
<!-- frag:MEDULLA-IDENTITY-R766 -->
- The catalog is `crates/medulla-capabilities/src/scopes.rs:57` and the share gate is `crates/medulla-server-router-arms-request-boundary/src/dispatch/router/share.rs:16` (row MEDULLA-IDENTITY-R766).
- `workflow:read` is `crates/medulla-capabilities/src/scopes.rs:371` and `runs:control` is `:288` (row MEDULLA-IDENTITY-R766).
<!-- /frag:MEDULLA-IDENTITY-R766 -->
<!-- frag:MEDULLA-IDENTITY-R767 -->
- The neighbours are `crates/medulla-capabilities/src/scopes.rs:376` (`workspace:read`) and `:377` (`workspace:write`) and the role table is `crates/medulla-identity-core-types-store/src/store/modes.rs:30` (row MEDULLA-IDENTITY-R767).
<!-- /frag:MEDULLA-IDENTITY-R767 -->
<!-- frag:MEDULLA-IDENTITY-R768 -->
- The parked list is `crates/medulla-server-auth/src/access/read_classification.rs:934` and the gate test is `crates/medulla-server-auth/src/access.rs:1507` (row MEDULLA-IDENTITY-R768).
- The not-yet-served refusal is `crates/medulla-h-graph/src/graph_ops/terminal.rs:95` (row MEDULLA-IDENTITY-R768).
<!-- /frag:MEDULLA-IDENTITY-R768 -->

## Assumptions

- A-1: The arbora issuer is one entry of the engine trust list, not a second verifier. Status: resolved-by-fact `crates/medulla-server-api-knob-config/src/oidc.rs:307` (`IssuerTrustList`, the ordered multi-issuer list of MEDULLA-IDENTITY-R001). Decision: `MEDULLA-IDENTITY-R001` wires the one list, and its entry holds the service-only kind.
- A-2: One engine serves one tenant per door, and sharing across engines goes through arbora federation. Status: resolved-by-fact `MEDULLA-IDENTITY-R727.1`. Decision: the retired rows `R727.2` to `R727.4` stay retired.
- A-3: A refusal clause names the code the caller receives on the wire. Status: decided D-4. Decision: an internal error type that maps to a wire code is not a refusal code of the row.
- A-4: A commons share keeps no copy. Status: decided D-1. Decision: `MEDULLA-IDENTITY-R023.13.7` holds, and the copy text of `R023.13.2` is historical.
- A-5: A background job acts with its originator's authority. Status: decided D-2. Decision: `MEDULLA-IDENTITY-R761.1` owns the rule, and housekeeping uses the one maintenance principal of `MEDULLA-IDENTITY-R760.3`.

## Gap sweep

- crud: MEDULLA-IDENTITY-R733 (SCIM client credentials) and MEDULLA-IDENTITY-R704.1 (resource grants)
- consumers: MEDULLA-IDENTITY-R003.9 (arbora sandbox) and MEDULLA-IDENTITY-R736 (arbora served operations)
- config: MEDULLA-IDENTITY-R610.5 (read-audit queue depth knob)
- docs: n/a: the spec's quickstart.md is the operator guide, and no row adds a separate document
- observability: MEDULLA-IDENTITY-R023.5 (read audit) and MEDULLA-IDENTITY-R023.14 (operator audit read)
- security-privacy: MEDULLA-IDENTITY-R002 (atomic audit) and MEDULLA-IDENTITY-R727.1 (tenant separation)
- performance: MEDULLA-IDENTITY-R003.2 (measured anonymous admission budget)
- deploy: MEDULLA-IDENTITY-R003.7 (offline conversion of a stopped store)
- non-goals: n/a: request routing, placement and the arbora door's own admission belong to other specs

## Contradictions

- same-repo: C-1, C-2, C-3, C-4, C-5, C-6, C-7, C-8, C-9, C-12, C-13, C-14, C-15
- cross-repo-index: C-10
- constitution: C-11
- ecosystem-boundaries: none found. The engine keeps facts, policy tables and scope registration. Arbora reads them through served methods
- C-1: `MEDULLA-IDENTITY-R001` and `crates/medulla-server-api-knob-config/src/oidc.rs` say one trust list, but `crates/medulla-server/src/issuer_trust.rs:51` holds a second `IssuerTrustList`, and neither is wired to admission. Resolution: decided D-3; the wiring keeps one list
- C-2: Rows `R720.1`, `R721.1`, `R721.3` and `R722.2` name `TRANSITION_REFUSED`, but callers receive `GOVERNED_CONFLICT`, `IDENTITY_PRECONDITION_FAILED` and `ELEVATION_CONFLICT`. Resolution: decided D-4; the clauses name the wire codes
- C-3: Refusal text disagrees with the code in `R700.4` (`IDENTITY_STORE_MANAGED`), `R702` (`IDENTITY_FULL`, `IDENTITY_NOT_FOUND`), `R023.3` (`QUERY_UNSCOPABLE`, `AUDIT_UNAVAILABLE`), `R760.1` (`ACCESS_DENIED`) and `R760.2` (`INVALID_ARGUMENT`). Resolution: decided D-4; the clauses name the wire codes
- C-4: `MEDULLA-IDENTITY-R706` names `ACCESS_DENIED`, but a filtered read hides the node (`crates/medulla-isolation/src/isolation/access_policy.rs:348`, `filter_view`). Resolution: decided D-5; the row refuses nothing
- C-5: `MEDULLA-IDENTITY-R023.13.2` describes a commons copy, and `MEDULLA-IDENTITY-R023.13.7` and the code keep none. Resolution: decided D-1; the share keeps no copy
- C-6: `MEDULLA-IDENTITY-R610.5` says one audit line per read, but `crates/medulla-h-query-read-explain-handlers/src/query/segment_filter.rs` queues a reservation and an outcome. Resolution: resolved `MEDULLA-IDENTITY-R023.5` states the two-phase audit, and the R610.5 clauses follow the code
- C-7: `MEDULLA-IDENTITY-R760.4` says the durable applier judges again and only `kg:admin` may write. The code judges once in `commit_prepare` and admits a system or admin caller. Resolution: decided D-6; the clauses state the specified behaviour
- C-8: `MEDULLA-IDENTITY-R003.6` says the serving handler calls `IssuerMaterial::rotate`, which exists only in a test module (`crates/medulla-server-auth/src/auth.rs:1901`). Resolution: decided D-6; the clauses state the specified behaviour
- C-9: `MEDULLA-IDENTITY-R006` says tenant provisioning grants commons Read, but the identity-store path at `crates/medulla-identity-core-types-store/src/store/tenant.rs` grants none. Resolution: decided D-6; the clauses state the specified behaviour
- C-10: Three references resolved to no row: `IDENTITY-R004.10.1`, `CONTRACT-R062.5` and `MEDULLA-PLACEMENT-R023`. Resolution: resolved `MEDULLA-IDENTITY-R003.9` now names `ARBORA-IDENTITY-R004.10.1`, `MEDULLA-IDENTITY-R725` names `MEDULLA-CONTRACT-R062.5`, and `MEDULLA-IDENTITY-R610` drops the placement consumer, since no placement crate uses `ShareScope`
- C-12: `MEDULLA-IDENTITY-R760.5` exempts System and a consensus apply. `refuse_row_writes` also exempts an admin-capability holder (`crates/medulla-server-mutation/src/mutation/row_write_guard.rs:26`). Resolution: decided D-11; the code is the contract
- C-13: `MEDULLA-IDENTITY-R723` named every served node write. `admit_node_write` gates `AddNode` and `CreateNodeIfAbsent` only (`crates/medulla-server-api-knob-config/src/client_session.rs`). Resolution: resolved `MEDULLA-IDENTITY-R723` names the two methods, and D-8 records the gap
- C-14: `MEDULLA-IDENTITY-R704.2` to `R704.6` named the deny reasons as refusals. The served method answers them in an ok reply (`crates/medulla-capabilities/src/domains/security.rs:25`). Resolution: decided D-4; the clauses name the wire codes only
- C-11: Constitution article R-III asks every row for two budgets and a benchmark. Most rows of this spec state none. Resolution: decided D-7; the hot-path rows carry the budgets
- C-15: `MEDULLA-IDENTITY-R764.1` proves that no operation of one tenant observes another tenant's state, but the tenant tree shares a parent tenant's graph with its child tenants, so a child tenant does observe shared parent state. Resolution: decided D-12; the theorem speaks of unauthorised observation, and a tenant-tree shared link is an authorised exception decided at the chokepoint (`MEDULLA-IDENTITY-R765.3`, `MEDULLA-IDENTITY-R765.4`).

## Decisions

- D-1: A commons share is the node's own `_shared_scope = commons`. The copy in the commons graph had no reader. The visibility rule already reads the source node's keys. The copy made two writes that can diverge. Removing it removes the divergence and the sweep.
- D-2: The steward rule belongs in the row filter, not in a service identity. The filter already decides what a caller sees, and the stewardship store already names who stewards which dataset. A general write-time row rule is `MEDULLA-IDENTITY-R760.5`.
- D-3: The one trust list is `IssuerTrustList` in `crates/medulla-server-api-knob-config/src/oidc.rs`. The wiring of `MEDULLA-IDENTITY-R001` deletes the copy in `crates/medulla-server` in the same change.
- D-4: A `Refuses:` clause lists the wire codes the cited code returns. The row prose keeps its historical names, and the clause is the contract.
- D-5: A hidden row is absent, not refused, so a read reveals no existence. `MEDULLA-IDENTITY-R706` refuses nothing.
- D-6: Where the cited code is partly built, the clauses state the specified behaviour of the row. The unbuilt half stays in the row, and its status is computed from the tests.
- D-8: The principal match of `MEDULLA-IDENTITY-R705` and `MEDULLA-IDENTITY-R723` gates the two create writers only. A `CompareAndSetNodeFields`, `RemoveNode` or `BatchUpdate` on a visible session or workstream node passes it. The rows state the built gate. Extending the match to every generic writer is a separate amendment.
- D-9: The residual typed writers of `MEDULLA-IDENTITY-R760.5` are not listed yet. The row's residual sentence names a next-train sweep. This review invents no list.
- D-10: The row guards of `MEDULLA-IDENTITY-R760.4` and `MEDULLA-IDENTITY-R760.5` judge the serving projection before the write transaction. A concurrent key change can land between the check and the apply. The specified durable re-judgment of `MEDULLA-IDENTITY-R760.4` closes this race. The visibility rule takes the same re-judgment in that change.
- D-11: An admin-capability holder is a privileged writer for both row guards. This matches the privileged caller of `MEDULLA-IDENTITY-R760.4`. The code is the contract, and the exemption list of `MEDULLA-IDENTITY-R760.5` is historical.
- D-7: The latency and memory budgets of this spec live in its hot-path rows (`MEDULLA-IDENTITY-R003.2`, `MEDULLA-IDENTITY-R023.6`, `MEDULLA-IDENTITY-R610.6`). A per-row budget for each control-plane row is a separate amendment, not a readiness edit.
- D-12: Tenant graph ownership is recorded, not inferred: the owner decision of 2026-12-15 records the owning tenant as a (kind, id) pair in the graph registry entry at creation, removes both graph-name parsers, decides access at the one access chokepoint by the caller's role in the owning tenant (reader, writer, admin), keeps per-graph grants for the tenant-tree shared links and the explicit elevations only, gives a job exactly its originator's rights, cuts over hard with one upgrade step that records every existing owner from the canonical name once, and never lets an explicit RBAC Deny be overridden by a tenant role or a share. It retires `MEDULLA-IDENTITY-R700` and its children, and `MEDULLA-IDENTITY-R765` specifies it.

## Alternatives

- One verifier per surface, each with its own issuer. Rejected: two trust authorities can disagree, and `MEDULLA-IDENTITY-R001` needs one ordered list.
- A copy of each commons share in the commons graph. Rejected: nothing read it, and two writes can diverge.
- A steward service identity that writes approvals. Rejected: the row filter already decides visibility, and a fixed actor hides the real caller.
- A distinct refusal for a hidden row. Rejected: the code reveals that the row exists.
- Fixed service actors for background jobs. Rejected: the job must carry its originator's authority, re-checked at execution.
- Ownership inferred from graph names and write signals, applied as reversible per-graph grants. Rejected: the owner decision of 2026-12-15 (D-12) records the owning tenant in the graph registry instead; a name can be renamed and a signal can be stale, and a per-graph grant for every member duplicates the tenant role the chokepoint already decides.

## Competitive techniques and target derivation (R770, R771, R772)

- Accounting key: a specialist multi-tenant engine keys usage on a tenant record rather than on a name convention. R770 uses the owner field that already controls access, so the accounting and access keys cannot diverge.
- Crypto-shredding: each tenant has its own data key wrapped by a master key; destroying the wrapped key makes every copy of that tenant's ciphertext unreadable, including copies in logs and object roots. Rotation re-wraps only the small tenant keys, so the cost is per key (0.2 ms of AES key wrap plus one row write, 1 ms target) and not per byte.
- Shred time: quiescing writes, one key-row delete and one fsync; for a 100 MiB tenant the dominant cost is the write fence drain, bounded by 2 s.
- Attribute policy: a claim predicate compiled to a sorted table costs one binary search per predicate; 16 predicates at about 1 microsecond each fit the 20 microsecond target.
- Retention: a window per data class and a hold flag per graph, evaluated by the one existing sweeper.

- MEDULLA-IDENTITY-R770: The owning tenant is the accounting and retention key. Closed by: MEDULLA-IDENTITY-R770
- MEDULLA-IDENTITY-R771: A key per tenant, and deleting the key deletes the data. Closed by: MEDULLA-IDENTITY-R771
- MEDULLA-IDENTITY-R772: Retention and attribute policy attached to the graph. Closed by: MEDULLA-IDENTITY-R772

## Review

- Author: spec-readiness author agent EIS
- Reviewer: spec-readiness reviewer agent EIS-R
- R-1: `MEDULLA-IDENTITY-R023.13.5` held its clauses inside a code span of the test cell. An escaped pipe hid the cell boundary. Closed by: MEDULLA-IDENTITY-R023.13.5
- R-2: `MEDULLA-IDENTITY-R023.13.5` cited `share.rs` in a crate that does not hold it. The file is in `medulla-server-router-arms`. Closed by: MEDULLA-IDENTITY-R023.13.5
- R-3: `MEDULLA-IDENTITY-R704.2` refused the deny reasons, which the method answers in an ok reply. The wire refusals are the scope gate and the tenant door. Closed by: MEDULLA-IDENTITY-R704.2
- R-4: `MEDULLA-IDENTITY-R704.3` to `R704.6` refused `RESOURCE_GRANT_MISSING`, which is a reply reason, not a wire code. Closed by: MEDULLA-IDENTITY-R704.3
- R-5: `MEDULLA-IDENTITY-R726` refused `UNIT_OUT_OF_SCOPE`, but its trigger path hides a unit and refuses nothing. Closed by: MEDULLA-IDENTITY-R726
- R-6: `MEDULLA-IDENTITY-R723` claimed a gate on every served node write. The code gates two create methods only. Closed by: MEDULLA-IDENTITY-R723
- R-7: The authz cells of `MEDULLA-IDENTITY-R705` and `MEDULLA-IDENTITY-R723` hid the writers the gate skips. Closed by: decided D-8
- R-8: `MEDULLA-IDENTITY-R742` refused `IDENTITY_INVALID`, which only the record write returns, not its submit trigger. Closed by: MEDULLA-IDENTITY-R742
- R-9: The authz cell of `MEDULLA-IDENTITY-R760.5` omitted the admin exemption of the code. Closed by: decided D-11
- R-10: The race cells of `MEDULLA-IDENTITY-R760.2`, `R760.4` and `R760.5` were `n/a`, but the check runs before the write transaction. Closed by: decided D-10
- R-11: `MEDULLA-IDENTITY-R760.5` says research.md lists the residual writers, and it lists none. Closed by: decided D-9
- R-12: The review checked C-1 to C-11, D-1 to D-7 and both cross-repo IDs. It checked every refusal code and authz cell against the code. Closed by: MEDULLA-IDENTITY-R001
