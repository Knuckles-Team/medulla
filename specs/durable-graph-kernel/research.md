# Research: durable graph kernel decisions

## Grounding

- Write admission: `crates/medulla-transaction/src/kernel.rs:98` (`MutationKernel::admit`) admits every MutationBatch (MEDULLA-DURABLE-KERNEL-R043).
- Write envelope: `crates/medulla-protocol-types/src/mutation_batch/model/batch.rs:56` defines `MutationBatch`.
- Envelope screen: `crates/medulla-protocol-types/src/change_envelope.rs:294` (`ChangeEnvelope::validate`) owns the attested-text rule of MEDULLA-DURABLE-KERNEL-R043.7.
- Outbox head rule: `crates/medulla-transaction/src/outbox/claim.rs:698` (`head_only_attempt`) and the operator route `crates/medulla-h-jobs-executor-quality/src/mutation_outbox.rs` (MEDULLA-DURABLE-KERNEL-R001).
- Layout lineage: `crates/medulla-storage/src/owner/lineage.rs:913` (`layout_predecessors`) drives upgrade refusal and migration (MEDULLA-DURABLE-KERNEL-R003, MEDULLA-DURABLE-KERNEL-R060).
- Served dispatch: `crates/medulla-server-router/src/dispatch/request_boundary.rs:95` (`dispatch_with_context`) is the one authorization chokepoint of served methods.
- Work items: `crates/medulla-work-store/src/redb_store/work_item/dispatch.rs:44` (`apply_work_item_rows`) applies every WorkItem family write.
- Job plane: `crates/medulla-jobs/src/store.rs:1371` (`fail_attempt_fenced`) applies the durable retry policy (MEDULLA-DURABLE-KERNEL-R082.8).
- KV modality: `crates/medulla-server-blob/src/kv/dispatch_handlers.rs:183` (`refuse_reserved_namespace`) guards every served KV write (MEDULLA-DURABLE-KERNEL-R102.2).
- Change feed: `crates/medulla-h-graph/src/graph_ops/graph_change_feed.rs:75` (`live_limits`) answers MEDULLA-DURABLE-KERNEL-R043.100.5.
- Recovery: `crates/medulla-persistence-shardops/src/backup.rs` (`restore_graph_shards`) restores bundle shards (MEDULLA-DURABLE-KERNEL-R862.1).
- Refusal codes: every `Refuses:` code is in the engine refusal tables, for example `KV_MODEL_VERSION_MISMATCH` at `crates/medulla-wire-msg/src/kvcache_http/mod.rs:168`.
- Cross-repo consumers: ARBORA-A2A-R001.7 (peer registry) and MEDULLA-CONTRACT-R001.4.1 (wire vectors) consume rows of this spec.
<!-- frag:MEDULLA-DURABLE-KERNEL-R881.1 -->
- MEDULLA-DURABLE-KERNEL-R881.1: the modelled code is `crates/medulla-raft/src/raft/node.rs` and the runner is `proof_check::check_model` in `crates/medulla-prover/src/proof_check.rs` (new, MEDULLA-FORMAL-VERIFICATION-R001.1); the gate row is MEDULLA-FORMAL-VERIFICATION-R001.2.
<!-- /frag:MEDULLA-DURABLE-KERNEL-R881.1 -->
<!-- frag:MEDULLA-DURABLE-KERNEL-R881.2 -->
- MEDULLA-DURABLE-KERNEL-R881.2: the modelled code is `crates/medulla-raft/src/raft/node.rs` and the runner is `proof_check::check_model` in `crates/medulla-prover/src/proof_check.rs` (new, MEDULLA-FORMAL-VERIFICATION-R001.1); the gate row is MEDULLA-FORMAL-VERIFICATION-R001.2.
<!-- /frag:MEDULLA-DURABLE-KERNEL-R881.2 -->
<!-- frag:MEDULLA-DURABLE-KERNEL-R881.3 -->
- MEDULLA-DURABLE-KERNEL-R881.3: the modelled code is `crates/medulla-raft/src/raft/node.rs` and the runner is `proof_check::check_model` in `crates/medulla-prover/src/proof_check.rs` (new, MEDULLA-FORMAL-VERIFICATION-R001.1); the gate row is MEDULLA-FORMAL-VERIFICATION-R001.2.
<!-- /frag:MEDULLA-DURABLE-KERNEL-R881.3 -->
<!-- frag:MEDULLA-DURABLE-KERNEL-R881.4 -->
- MEDULLA-DURABLE-KERNEL-R881.4: the modelled code is `crates/medulla-raft/src/raft/node.rs` and the runner is `proof_check::check_model` in `crates/medulla-prover/src/proof_check.rs` (new, MEDULLA-FORMAL-VERIFICATION-R001.1); the gate row is MEDULLA-FORMAL-VERIFICATION-R001.2.
<!-- /frag:MEDULLA-DURABLE-KERNEL-R881.4 -->
<!-- frag:MEDULLA-DURABLE-KERNEL-R881.5 -->
- MEDULLA-DURABLE-KERNEL-R881.5: the modelled code is `crates/medulla-raft-membership/src/lib.rs` and the runner is `proof_check::check_model` in `crates/medulla-prover/src/proof_check.rs` (new, MEDULLA-FORMAL-VERIFICATION-R001.1); the gate row is MEDULLA-FORMAL-VERIFICATION-R001.2.
<!-- /frag:MEDULLA-DURABLE-KERNEL-R881.5 -->
<!-- frag:MEDULLA-DURABLE-KERNEL-R881.6 -->
- MEDULLA-DURABLE-KERNEL-R881.6: the modelled code is `crates/medulla-transaction/src/commit.rs` and the runner is `proof_check::check_model` in `crates/medulla-prover/src/proof_check.rs` (new, MEDULLA-FORMAL-VERIFICATION-R001.1); the gate row is MEDULLA-FORMAL-VERIFICATION-R001.2.
<!-- /frag:MEDULLA-DURABLE-KERNEL-R881.6 -->
<!-- frag:MEDULLA-DURABLE-KERNEL-R881.7 -->
- MEDULLA-DURABLE-KERNEL-R881.7: the modelled code is `crates/medulla-server-graph/src/dispatch/change_envelope.rs` and the runner is `proof_check::check_model` in `crates/medulla-prover/src/proof_check.rs` (new, MEDULLA-FORMAL-VERIFICATION-R001.1); the gate row is MEDULLA-FORMAL-VERIFICATION-R001.2.
<!-- /frag:MEDULLA-DURABLE-KERNEL-R881.7 -->
<!-- frag:MEDULLA-DURABLE-KERNEL-R882.1 -->
- R882.1: the seam is `crates/medulla-protocol-types/src/mutation_batch/fault.rs:56` (`armed`) and the readiness report is built at `crates/medulla-observe/src/report.rs:70`; the campaign flag already exists in `tests/release_campaigns/campaign_runner.py:38`.
<!-- /frag:MEDULLA-DURABLE-KERNEL-R882.1 -->
<!-- frag:MEDULLA-DURABLE-KERNEL-R880 -->
- R880: the code speaks version 1 only (`RAFT_WIRE_VERSION` in `crates/medulla-raft/src/raft/network.rs`); the row replaces its constants, the derivation of the session key and the hello of both sides.
<!-- /frag:MEDULLA-DURABLE-KERNEL-R880 -->
<!-- frag:MEDULLA-DURABLE-KERNEL-R886.1 -->
- The crate `crates/medulla-outbound-tls` does not exist at the branch head; row MEDULLA-DURABLE-KERNEL-R886.1 creates it, and the parked work is recorded in specs/durable-graph-kernel/research.md row R860.7.
- Every outbound client site is named by rows MEDULLA-DURABLE-KERNEL-R886.3, R886.4 and R886.5.
<!-- /frag:MEDULLA-DURABLE-KERNEL-R886.1 -->
<!-- frag:MEDULLA-DURABLE-KERNEL-R068.2 -->
- A Prepared saga record holds only `sha256:<digest>` of the request: `crates/medulla-server-api/src/batch_compile/compile.rs:413`.
- The ledger scan: `crates/medulla-transaction/src/read.rs:94` (`read_batches`).
- The sealed-plan precedent and the whole-graph before image: `crates/medulla-server-graph-served-methods/src/dispatch/sparql_update.rs:119` (`SparqlRecoveryPlan`) and `:688` (`sparql_rollback_methods`).
- The idempotent coordinated child commit: `crates/medulla-h-txn/src/txn/commit_multi_graph.rs:100`.
- Startup insertion point: `src/main.rs:656` (`recover_durable_catalog`).
- Readiness structure: `crates/medulla-types-contract/src/readiness_report.rs:56`, row MEDULLA-OBSERVE-R007.5. Rejected exiting at the budget (the first design) and rejected refusing to start above 10000 sagas because both turn a slow or large ledger into a crash loop; the budget only reports and the engine pages through the ledger. Rejected a persisted quarantine marker because the quarantine is a pure function of the Prepared sagas recovery could not finish, so it is rebuilt at each start and the only durable act is the admin release of R068.4.
<!-- /frag:MEDULLA-DURABLE-KERNEL-R068.2 -->
<!-- frag:MEDULLA-DURABLE-KERNEL-R886.2 -->
- Path-valued loader precedent: `crates/medulla-server-api-knob-config/src/knob_config.rs:1392` (`load_allowed_roots`) and `:1432` (`install_allowed_roots`).
<!-- /frag:MEDULLA-DURABLE-KERNEL-R886.2 -->
<!-- frag:MEDULLA-DURABLE-KERNEL-R886.3 -->
- S3 client construction sites: `crates/medulla-persistence/src/object_store_backend/client.rs`, `crates/medulla-server-blob/src/blob/s3.rs`, `crates/medulla-persistence-ops/src/cold_tier_impl.rs` and `crates/medulla-persistence-ops/src/store_upgrade/graph_copy.rs`, each named by row MEDULLA-DURABLE-KERNEL-R886.3.
<!-- /frag:MEDULLA-DURABLE-KERNEL-R886.3 -->
<!-- frag:MEDULLA-DURABLE-KERNEL-R886.4 -->
- Planner construction: `crates/medulla-h-query-read/src/nl.rs` `build_nl_planner` and `crates/medulla-nlq/src/nl.rs` `build_agent`, named by row MEDULLA-DURABLE-KERNEL-R886.4.
<!-- /frag:MEDULLA-DURABLE-KERNEL-R886.4 -->
<!-- frag:MEDULLA-DURABLE-KERNEL-R886.5 -->
- Vendored patch crates: `Cargo.toml:2813` to `Cargo.toml:2815` (`opendal-core`, `opendal-service-s3`, `iceberg-storage-opendal` paths under `vendor/security-patches`).
- Feature wiring: `crates/medulla-sql/Cargo.toml:73` (`iceberg-federation`).
<!-- /frag:MEDULLA-DURABLE-KERNEL-R886.5 -->
<!-- frag:MEDULLA-DURABLE-KERNEL-R867.1.1 -->
- MEDULLA-DURABLE-KERNEL-R867.1.1: the lease and cell code is `crates/medulla-mutation-types/src/capacity_lease.rs` and the store is `crates/medulla-resource-store/src/redb_store/capacity_lease.rs`; the parent row is MEDULLA-DURABLE-KERNEL-R867.1.
<!-- /frag:MEDULLA-DURABLE-KERNEL-R867.1.1 -->
<!-- frag:MEDULLA-DURABLE-KERNEL-R867.1.2 -->
- MEDULLA-DURABLE-KERNEL-R867.1.2: the lease and cell code is `crates/medulla-mutation-types/src/capacity_lease.rs` and the store is `crates/medulla-resource-store/src/redb_store/capacity_lease.rs`; the parent row is MEDULLA-DURABLE-KERNEL-R867.1.
<!-- /frag:MEDULLA-DURABLE-KERNEL-R867.1.2 -->
<!-- frag:MEDULLA-DURABLE-KERNEL-R867.1.3 -->
- MEDULLA-DURABLE-KERNEL-R867.1.3: the lease and cell code is `crates/medulla-mutation-types/src/capacity_lease.rs` and the store is `crates/medulla-resource-store/src/redb_store/capacity_lease.rs`; the parent row is MEDULLA-DURABLE-KERNEL-R867.1.
<!-- /frag:MEDULLA-DURABLE-KERNEL-R867.1.3 -->
<!-- frag:MEDULLA-DURABLE-KERNEL-R867.1.4 -->
- MEDULLA-DURABLE-KERNEL-R867.1.4: the lease and cell code is `crates/medulla-mutation-types/src/capacity_lease.rs` and the store is `crates/medulla-resource-store/src/redb_store/capacity_lease.rs`; the parent row is MEDULLA-DURABLE-KERNEL-R867.1.
<!-- /frag:MEDULLA-DURABLE-KERNEL-R867.1.4 -->
<!-- frag:MEDULLA-DURABLE-KERNEL-R867.1.5 -->
- MEDULLA-DURABLE-KERNEL-R867.1.5: the lease and cell code is `crates/medulla-mutation-types/src/capacity_lease.rs` and the store is `crates/medulla-resource-store/src/redb_store/capacity_lease.rs`; the parent row is MEDULLA-DURABLE-KERNEL-R867.1.
<!-- /frag:MEDULLA-DURABLE-KERNEL-R867.1.5 -->
<!-- frag:MEDULLA-DURABLE-KERNEL-R887 -->
- Task kind table and constant precedent: `crates/medulla-jobs/src/schedule.rs:311` (`PAPER_INTAKE_TASK_KIND`) and `:352` (`job_for_task_kind`).
- Tick branch precedent: `crates/medulla-h-jobs/src/jobs/schedule_tick.rs:801` and `enqueue_paper_intake` at `:891`.
- The cited `crates/medulla-h-admin/src/boot_maintenance.rs` holds no schedule tick; row MEDULLA-DURABLE-KERNEL-R887 now names the real file.
<!-- /frag:MEDULLA-DURABLE-KERNEL-R887 -->
<!-- frag:MEDULLA-DURABLE-KERNEL-R078.1 -->
- The stamp and its call sites: `stamp_transaction_time` in `crates/medulla-server-api/src/mutation_apply.rs`, called from `crates/medulla-h-graph-gateway/src/graph_ops/gateway_graph_routes.rs`, and `stamp_proposed_nodes` in `crates/medulla-server-graph/src/dispatch/graph_pipeline/dispatch_helpers.rs`.
- The node fields: `crates/medulla-types/src/types.rs:64` (`NodeData.tx_from`).
- The batch operation names `add_node` and `upsert_node`: `crates/medulla-graph-algos/src/algorithms/batch.rs:203`.
- The stamp differs on every attempt, so every comparison of two attempts excludes it: the canonical payload digest, the replay comparison of the replicated store, the projection payload digest and the sealed-record rewrite.
<!-- /frag:MEDULLA-DURABLE-KERNEL-R078.1 -->
<!-- frag:MEDULLA-DURABLE-KERNEL-R888 -->
- Process-wide knob slots at the branch head: `crates/medulla-server-api-knob-config/src/knob_config.rs:1450` (`install`), `crates/medulla-graph-core/src/rls.rs:353` (`SOURCE_ACL_STALE_AFTER_S`) and `crates/medulla-graph-core/src/graph/node_history.rs:29` (`NODE_HISTORY_LIMIT`).
- Process-wide registries: `crates/medulla-core/src/view_status.rs:83`, `crates/medulla-federation/src/federation_opt/limiter.rs:114`, `crates/medulla-h-decide-base/src/decide/drift_registry.rs:444`.
- The knob that the retention test shares across tests: `tests/memory_sync_served.rs:28` (`install_knobs`), row MEDULLA-DURABLE-KERNEL-R085.7.
<!-- /frag:MEDULLA-DURABLE-KERNEL-R888 -->
<!-- frag:MEDULLA-DURABLE-KERNEL-R889 -->
- Graph lane: `crates/medulla-server-api-knob-config/src/routed_write_coalescer.rs:356` (`lock_graph`), taken by `crates/medulla-server-mutation/src/mutation_batch/commit/internal.rs:168`.
- Maintenance admission without the lane: `crates/medulla-persistence/src/redb_backend/writer_thread.rs:402` and `crates/medulla-store-apply/src/redb_store/control.rs:59`.
<!-- /frag:MEDULLA-DURABLE-KERNEL-R889 -->
<!-- frag:MEDULLA-DURABLE-KERNEL-R086.4 -->
- Production install: `src/main.rs:1679` to `src/main.rs:1693`.
- Registry install and future graphs: `crates/medulla-core/src/registry.rs:595`.
- Bound test: `crates/medulla-persistence-tests/src/read_through_wiring_tests.rs:18`.
<!-- /frag:MEDULLA-DURABLE-KERNEL-R086.4 -->
<!-- frag:MEDULLA-DURABLE-KERNEL-R884.1 -->
- The commit that ends a durable write: `crates/medulla-storage/src/physical/root.rs:100` (`ValidatedWrite::commit`); the write begin that will refuse: `:240` (`begin_write`).
- Readiness report assembly: `crates/medulla-observe/src/report.rs:27` (`report_of`) and the probe `crates/medulla-server-obs/src/obs/http/mod.rs:371`.
- The blocker kind named by row MEDULLA-OBSERVE-R007.6 is carried by the existing `Blocker.reason_code` (`crates/medulla-types-contract/src/readiness_report.rs:35`); no `ReadinessBlockerKind` type exists at the branch head.
<!-- /frag:MEDULLA-DURABLE-KERNEL-R884.1 -->
<!-- frag:MEDULLA-DURABLE-KERNEL-R884.2 -->
- Shutdown path: `crates/medulla-server/src/server_startup.rs:380` (`spawn_shutdown_watchdog`) and `crates/medulla-server/src/transport.rs:110` (`ShutdownCoordinator::trigger`); the main exit is `src/main.rs:620` (`flush_durable_state` then `Ok(())`, exit 0 today).
- The clean-shutdown marker that the exit skips: row MEDULLA-DURABLE-KERNEL-R006.3.
<!-- /frag:MEDULLA-DURABLE-KERNEL-R884.2 -->
<!-- frag:MEDULLA-DURABLE-KERNEL-R101.7.1 -->
- The claim and the fence: `crates/medulla-jobs/src/store.rs:880` and `crates/medulla-jobs/src/store.rs:2572`.
- The caller: `crates/medulla-h-jobs/src/jobs/downtime_worker.rs:52`.
<!-- /frag:MEDULLA-DURABLE-KERNEL-R101.7.1 -->
<!-- frag:MEDULLA-DURABLE-KERNEL-R860.8 -->
- Current ring default install: `crates/medulla-wire/src/pgwire/mod.rs:423`.
- Manifest feature lists: `Cargo.toml:1800`, `crates/medulla-wire/Cargo.toml:44`, `crates/medulla-wire-core/Cargo.toml:56`.
<!-- /frag:MEDULLA-DURABLE-KERNEL-R860.8 -->
<!-- frag:MEDULLA-DURABLE-KERNEL-R885.1 -->
- The durable ledger and its table keys: `crates/medulla-server-api-knob-config/src/request_replay.rs:171` (`REPLAY_TABLE`), `:229` (`RedbReplayLedger`), `:261` (`seal`), `:282` (`cover`), `:312` (`restore`); the in-memory cap at `:49`.
- The path `crates/medulla-server-api/src/request_replay.rs` cited by the draft row does not exist; the ledger lives in `crates/medulla-server-api-knob-config`. (row MEDULLA-DURABLE-KERNEL-R885)
<!-- /frag:MEDULLA-DURABLE-KERNEL-R885.1 -->
<!-- frag:MEDULLA-DURABLE-KERNEL-R885.2 -->
- Non-mutating-only ledger use: `crates/medulla-server-auth/src/auth.rs:1126` (`!medulla_capabilities::policy(&req.method).mutates && !replay.check_and_record(presented)?`).
- Closed code list: `crates/medulla-types-contract/src/contract/server_error_code.rs:8` (`ServerErrorCode`).
<!-- /frag:MEDULLA-DURABLE-KERNEL-R885.2 -->
<!-- frag:MEDULLA-DURABLE-KERNEL-R083.10.1 -->
- The fact type: `crates/medulla-work-types/src/memory.rs:629` (`MemoryRecord`).
- The block key: `crates/medulla-kvcache/src/version.rs:57` (`KvBlockKey`).
- The route pattern: `crates/medulla-wire-msg/src/kvcache_http/promote.rs:26` (`route`).
<!-- /frag:MEDULLA-DURABLE-KERNEL-R083.10.1 -->
<!-- frag:MEDULLA-DURABLE-KERNEL-R083.10.2 -->
- Eviction primitive: `crates/medulla-kvcache/src/tiered.rs:657` (`evict`).
- Rendition keys: row MEDULLA-DURABLE-KERNEL-R083.9.2.
<!-- /frag:MEDULLA-DURABLE-KERNEL-R083.10.2 -->
<!-- frag:MEDULLA-DURABLE-KERNEL-R083.10.3 -->
- The block route and cold adoption: `crates/medulla-wire-msg/src/kvcache_http/mod.rs:1097` and `crates/medulla-kvcache/src/tiered.rs:536` (`adopt_cold`).
- The rebuild-cost header: `crates/medulla-wire-msg/src/kvcache_http/mod.rs:162`.
<!-- /frag:MEDULLA-DURABLE-KERNEL-R083.10.3 -->
<!-- frag:MEDULLA-DURABLE-KERNEL-R083.10.4 -->
- The tally and charge: `crates/medulla-wire-msg/src/kvcache_http/mod.rs:373`; the knob: `crates/medulla-server-api-knob-config/src/knob_config.rs:252`.
- The refusal of the bound: row MEDULLA-DURABLE-KERNEL-R083.9.4.
<!-- /frag:MEDULLA-DURABLE-KERNEL-R083.10.4 -->
<!-- frag:MEDULLA-DURABLE-KERNEL-R083.10.5 -->
- The route pattern: `crates/medulla-wire-msg/src/kvcache_http/promote.rs:26`; the dispatch: `crates/medulla-wire-msg/src/kvcache_http/mod.rs:906`.
- The knob declaration pattern: `crates/medulla-server-api-knob-config/src/knob_config.rs:252`.
<!-- /frag:MEDULLA-DURABLE-KERNEL-R083.10.5 -->
<!-- frag:MEDULLA-DURABLE-KERNEL-R083.10.6 -->
- The tier error table: `crates/medulla-kvcache/src/contract.rs:23`; the mapping: `crates/medulla-wire-msg/src/kvcache_http/mod.rs:1156` (`tier_refusal`).
- The existing KV codes: `crates/medulla-types-contract/src/contract/server_error_code.rs:701`.
<!-- /frag:MEDULLA-DURABLE-KERNEL-R083.10.6 -->
<!-- frag:MEDULLA-DURABLE-KERNEL-R083.10.7 -->
- The policy metrics: `crates/medulla-wire-msg/src/kvcache_http/metrics.rs:180` (`metrics::global`); the stats answer: `crates/medulla-wire-msg/src/kvcache_http/mod.rs:645`.
<!-- /frag:MEDULLA-DURABLE-KERNEL-R083.10.7 -->
<!-- frag:MEDULLA-DURABLE-KERNEL-R083.10.8 -->
- Existing bench layout: `crates/medulla-kvcache/benches/promote.rs`; receipt writer: `benches/common/claim.rs:10`.
<!-- /frag:MEDULLA-DURABLE-KERNEL-R083.10.8 -->
<!-- frag:MEDULLA-DURABLE-KERNEL-R083.10.9 -->
- The served test file and its listener: `tests/kvcache_http_served.rs:1`.
<!-- /frag:MEDULLA-DURABLE-KERNEL-R083.10.9 -->

## Assumptions

- A-1: A row whose code returns free text and no declared code refuses nothing coded. Status: resolved-by-fact `crates/medulla-transaction/src/outbox/cursor.rs:336`. Decision: such rows say `Refuses: none` or name the nearest declared code the dispatch maps the text to.
- A-2: A `planned` or `new` marker in a row may lag the code. Status: decided D-1. Decision: the clauses follow the code, and the markers stay for the owning lane to clear.
- A-3: A `Depends:` line outside the table was the row author's intent. Status: decided D-2. Decision: each such line moved into its row cell and replaced a guessed dependency.
- A-4: Failure-mode cells cite only rows of this spec. Status: resolved-by-fact MEDULLA-DURABLE-KERNEL-R083.9.6. Decision: the R083.9.5 cell that cited a contract row now cites R083.9.6.

## Gap sweep

- crud: MEDULLA-DURABLE-KERNEL-R102.3, MEDULLA-DURABLE-KERNEL-R072.1
- consumers: MEDULLA-DURABLE-KERNEL-R073, MEDULLA-DURABLE-KERNEL-R028.1.3.2
- config: MEDULLA-DURABLE-KERNEL-R076.2
- docs: MEDULLA-DURABLE-KERNEL-R102.1
- observability: MEDULLA-DURABLE-KERNEL-R820.5, MEDULLA-DURABLE-KERNEL-R013
- security-privacy: MEDULLA-DURABLE-KERNEL-R018, MEDULLA-DURABLE-KERNEL-R026, MEDULLA-DURABLE-KERNEL-R102.2
- performance: MEDULLA-DURABLE-KERNEL-R102.5, MEDULLA-DURABLE-KERNEL-R042.7
- deploy: MEDULLA-DURABLE-KERNEL-R038.100, MEDULLA-DURABLE-KERNEL-R070.4
- competitive-gap rows: MEDULLA-DURABLE-KERNEL-R078.2, MEDULLA-DURABLE-KERNEL-R028.1.4, MEDULLA-DURABLE-KERNEL-R820.7, MEDULLA-DURABLE-KERNEL-R891, MEDULLA-DURABLE-KERNEL-R890, MEDULLA-DURABLE-KERNEL-R892, MEDULLA-DURABLE-KERNEL-R893, MEDULLA-DURABLE-KERNEL-R894
- competitive-gap rows: MEDULLA-DURABLE-KERNEL-R078.2, MEDULLA-DURABLE-KERNEL-R028.1.4, MEDULLA-DURABLE-KERNEL-R820.7, MEDULLA-DURABLE-KERNEL-R891, MEDULLA-DURABLE-KERNEL-R890, MEDULLA-DURABLE-KERNEL-R892
- competitive-gap rows: MEDULLA-DURABLE-KERNEL-R078.2, MEDULLA-DURABLE-KERNEL-R028.1.4, MEDULLA-DURABLE-KERNEL-R820.7, MEDULLA-DURABLE-KERNEL-R891, MEDULLA-DURABLE-KERNEL-R890, MEDULLA-DURABLE-KERNEL-R892, MEDULLA-DURABLE-KERNEL-R893, MEDULLA-DURABLE-KERNEL-R894
- ordered append rows: MEDULLA-DURABLE-KERNEL-R899, MEDULLA-DURABLE-KERNEL-R900, MEDULLA-DURABLE-KERNEL-R898
- non-goals: n/a: the retired rows record what moved out, for example mirror sinks and finance primitives

## Contradictions

- same-repo: C-1, C-2, C-3, C-4, C-5, C-6, C-7, C-8, C-11
- cross-repo-index: C-9
- constitution: C-10; every served wait in this spec carries a deadline, for example `AwaitWatermark` of MEDULLA-DURABLE-KERNEL-R878
- ecosystem-boundaries: none found; the rows own engine storage, served methods and the engine Python client only
- C-1: R868 kept `crates/medulla-durable/src/agent_bus.rs`, while R095.1000 deleted it. Resolution: resolved `crates/medulla-work-types/src/agent_bus.rs:1`; R868 now names that file.
- C-2: R085.1 names `SyncState` and the field `state`, while R875.1 renames them. Resolution: resolved `crates/medulla-mutation-types/src/memory_sync.rs:391`; the code holds `SyncStanding`, and R875.1 owns the rename.
- C-3: R101.6 reads `DowntimeJobObservation.has_checkpoint`, which R101.5 does not list. Resolution: resolved `crates/medulla-work-types-orchestration/src/downtime.rs`; the field exists.
- C-4: R082.7 and R082.8 depended on each other after a guessed dependency. Resolution: decided D-2; both depend on R082.1 only.
- C-5: R076.1 states a `max_queue_depth` range of [100, 1,000,000] that `validate` does not enforce. `validate` does enforce the retry bounds at `crates/medulla-work-types/src/scheduler_config.rs:725` and line 814. Resolution: decided D-3; the clauses follow `crates/medulla-work-types/src/scheduler_config.rs:712`.
- C-6: R082.7 says the status tick derives from the lease, but the program path keeps a fixed tick. Resolution: decided D-3; `crates/medulla-h-jobs-executor-quality/src/jobs/executor_program.rs` keeps 250 ms.
- C-7: R024.1, R024.6, R024.7 and R024.8 name `register_*` functions the served source path does not call. Resolution: decided D-3; the served path is `foreign_source_handlers::try_handle`.
- C-8: R028.3, R028.5.x and R861.3 name refusal text the code returns uncoded. Resolution: decided D-3; `Refuses:` lists only declared codes, per A-1.
- C-10: Article R-III requires a latency budget, a memory budget and a benchmark per row. Most rows here state none. Resolution: decided D-6.
- C-11: R028.1 names `CHECKPOINT_STALE_REVISION` as registered, but `crates/medulla-types-contract/src/contract/server_error_code.rs` registers only three checkpoint codes. Resolution: decided D-3; `crates/medulla-work-store/src/redb_store/work_item/checkpoint.rs:263` refuses a stale revision as `CONFLICT`, and R028.1.3.2 states that.
- C-9: R028.1 and R028.1.2.3 named consumers by identifiers that the cross-repository index lacks. Resolution: resolved MERISTEM-RUN-R001.8 and MERISTEM-RUN-R001.9.2.1, the host checkpoint port and selection rows, now named in both rows.
- C-12: the assignment named one effect receipt per step through R820, but the receipt is one per `(work_item_id, attempt)` and ends the item. Resolution: decided D-3; R820.7 adds a step-keyed journal.
- C-13: the assignment called the cross-modal commit one redb transaction, but the semantic owner and the blob store are separate files. Resolution: decided D-3; R891 stores vector deltas and the reference in the graph shard.

## Decisions

- D-1: Status markers stay as written. Status is computed, so this lane adds clauses and fixes paths only.
- D-2: A stray `Depends:` line is the author's dependency. It replaces a guessed one, and a retired target moves to its live sibling.
- D-3: Where a row and its code disagree on behaviour, the clauses describe the code. The row text keeps the specified behaviour for the owning lane.
- D-4: Consumer rows of another repository that the index lacks are reported to the orchestrator, not deleted.
- D-5: A scope refusal at the request boundary belongs to the dispatch chokepoint of MEDULLA-DURABLE-KERNEL-R026. A row lists it in `Refuses:` only when the row's own path names a method-specific code.
- D-6: The readiness lane adds no budgets to existing rows. The owning lane adds the Article R-III budgets when it next amends a row.
- D-7: the competitive-gap rows state starting numeric targets; the first measurement on the target host replaces each one through its receipt.
- D-8: An ordered client log extends the stream log. The section "Ordered append on the stream log" shows why no other record fits and why no new store is needed.

## Alternatives

- Rewrite each disagreeing row to match the code. Rejected: that changes a specified behaviour without its owner.
- Drop the stray `Depends:` lines. Rejected: they carried the author's dependency graph.
- Invent codes for uncoded refusal text. Rejected: a `Refuses:` code must exist in the engine tables.
- A dedicated edit-log store. Rejected: the stream log already gives a durable order, offset reads, audit and replay, and R850 retired a second topic log as a duplicate.
- An `expected_offset` field on `StreamPublish`. Rejected: that method answers one number and takes one payload, so a conflict verdict and a batch would change a released shape.

## Review

- Author: spec-readiness author agent K
- Reviewer: spec-readiness reviewer agent DGK-R
- R-1: R028.1.3.2 listed `CHECKPOINT_STALE_REVISION`, which no code declares. A stale revision returns `CONFLICT`. Closed by: MEDULLA-DURABLE-KERNEL-R028.1.3.2
- R-2: R007.1 repeated its bound test sentence in the Verification cell. Closed by: MEDULLA-DURABLE-KERNEL-R007.1
- R-3: R043.100.4 carried its `Depends:` clause twice. Closed by: MEDULLA-DURABLE-KERNEL-R043.100.4
- R-4: R076.1 cited `validate` at line 74, not 712, and its Outcome omitted the enforced retry bounds. C-5 misstated those bounds. Closed by: MEDULLA-DURABLE-KERNEL-R076.1
- R-5: R082.7 said the tick and renewal were fixed, but `status_tick_ms` derives both from the lease. Closed by: MEDULLA-DURABLE-KERNEL-R082.7
- R-6: R043.101 triggered on a fresh nonce, which replays and never refuses `REPLAY_NONCE_CONSUMED`. Closed by: MEDULLA-DURABLE-KERNEL-R043.101
- R-7: R083.5 listed `KNOB_OUT_OF_RANGE` and `KV_FORMAT_UPGRADE_REQUIRED`, which the PUT path never emits. Closed by: MEDULLA-DURABLE-KERNEL-R083.5
- R-8: R022 triggered on the access check, but its codes come from approval, and two codes were missing. Closed by: MEDULLA-DURABLE-KERNEL-R022
- R-9: R042.100.1 listed two of the six measurement codes its trigger reaches. Closed by: MEDULLA-DURABLE-KERNEL-R042.100.1
- R-10: R085.4 listed `MEMSYNC_HOLDER_PENDING`, which is a success warning, and missed `MEMSYNC_NOT_AVAILABLE`. Closed by: MEDULLA-DURABLE-KERNEL-R085.4
- R-11: R038.100 listed `DURABILITY_CLASS_MISMATCH`, which startup never emits. R038.3 owns it. Closed by: MEDULLA-DURABLE-KERNEL-R038.100
- R-12: R860.1, R860.2, R860.4, R860.5 and R860.6 listed `ACCESS_DENIED`. The listeners answer native protocol errors and pgwire answers `INVALID_LOGIN`. Closed by: MEDULLA-DURABLE-KERNEL-R860.1
- R-13: R700.1 missed `RETENTION_HOLD_CHECK_REQUIRED` for an empty hold list. Closed by: MEDULLA-DURABLE-KERNEL-R700.1
- R-14: R028.5.2 and R028.5.3 listed codes the current-plan store returns as uncoded text. Closed by: MEDULLA-DURABLE-KERNEL-R028.5.3
- R-15: R039.4.1 described the store, but its code comes from the served refusal before storage. Closed by: MEDULLA-DURABLE-KERNEL-R039.4.1
- R-16: R084.2 implied the pure resolver names the conflict codes. Its R084.3 caller names them. Closed by: MEDULLA-DURABLE-KERNEL-R084.2
- R-17: R031.3 missed `AUDIT_WRITER_UNAVAILABLE`, which its matrix line already cites. Closed by: MEDULLA-DURABLE-KERNEL-R031.3
- R-18: R086.6 marked authz `n/a` for the served `EvictLRU`, which needs the node:admin scope. Closed by: MEDULLA-DURABLE-KERNEL-R086.6
- R-19: R003 missed `SQL_FORMAT_UPGRADE_REQUIRED`, which the store-upgrade tests reach. Closed by: MEDULLA-DURABLE-KERNEL-R003
- R-20: R027.2 listed four of the eleven governed codes its dispatcher emits. Closed by: MEDULLA-DURABLE-KERNEL-R027.2
- R-21: R049 said every retry replays. A re-sent nonce refuses `REPLAY_NONCE_CONSUMED`. Closed by: MEDULLA-DURABLE-KERNEL-R049
- R-22: R085.1 and R085.5 listed `MEMSYNC_CONTENT_MALFORMED`, which no code constructs. Closed by: MEDULLA-DURABLE-KERNEL-R085.1
- R-23: R095.1001 missed `BUS_SCOPE_REQUIRED`, and its race cell cited a benchmark row. Closed by: MEDULLA-DURABLE-KERNEL-R095.1001
- R-24: R028.6 listed `INVALID_ARGUMENT`, but the completion checks return uncoded text. Closed by: MEDULLA-DURABLE-KERNEL-R028.6
- R-25: R876.2 triggered on an existing node yet refused `NODE_NOT_FOUND`, and missed four neighborhood codes. Closed by: MEDULLA-DURABLE-KERNEL-R876.2
- R-26: R042.7 listed one of the five codes of its gate script. Closed by: MEDULLA-DURABLE-KERNEL-R042.7
- R-27: R750.750.1 missed `INVALID_ARGUMENT` for an invalid envelope field. Closed by: MEDULLA-DURABLE-KERNEL-R750.750.1
- R-28: R031.2 listed `STALE_VERSION`, but its path returns uncoded text. Closed by: MEDULLA-DURABLE-KERNEL-R031.2
- R-29: R861.3 listed `GRAPH_NOT_FOUND`, but the ensure step answers an uncoded unavailable error. Closed by: MEDULLA-DURABLE-KERNEL-R861.3
- R-30: R042.6 listed `BENCH_BASELINE_CREATED`, which is a passing line. Closed by: MEDULLA-DURABLE-KERNEL-R042.6
- R-31: R820.4 listed `GRAPH_SHARD_FORMAT_UPGRADE_REQUIRED`, which an effect request never reaches. Closed by: MEDULLA-DURABLE-KERNEL-R820.4
- R-32: R085.7 triggered on collection, but `MEMSYNC_RETENTION_EXHAUSTED` fires on a write over capacity. Closed by: MEDULLA-DURABLE-KERNEL-R085.7
- R-33: R028.4.3 missed `CONVERSATION_UNAVAILABLE` for a missing or foreign predecessor. Closed by: MEDULLA-DURABLE-KERNEL-R028.4.3
- R-34: R101.5 refused `INVALID_PARAMS` on a read its trigger did not name. Closed by: MEDULLA-DURABLE-KERNEL-R101.5
- R-35: R102.4 missed `INVALID_ARGUMENT` for a write to the reserved slot namespace. R102.3 lists it for the same guard. Closed by: MEDULLA-DURABLE-KERNEL-R102.4
- R-36: R063.2 triggered on version 2 only, but its code refuses any version other than 2 and 3. Closed by: MEDULLA-DURABLE-KERNEL-R063.2
- R-37: R086.7 implied the adapter emits its code. The graph read caller emits it. Closed by: MEDULLA-DURABLE-KERNEL-R086.7
- R-38: R028.3, R750.751, R079, R080.1 and R080.2 marked authz `n/a` for served methods that R026 covers. Closed by: MEDULLA-DURABLE-KERNEL-R028.3
- R-39: 48 clause sentences and 11 matrix cells ran past 20 words. Closed by: MEDULLA-DURABLE-KERNEL-R880
- R-40: The constitution sweep found nothing, but Article R-III budgets are absent from most rows. Closed by: decided D-6
- R-41: R085.2, R028.2.1 and R871 imply the boundary scope refusal in their matrix lines but omit it from `Refuses:`. Closed by: decided D-5
- R-42: R028.1 claims `CHECKPOINT_STALE_REVISION` is registered. Closed by: decided D-3
- R-43: The repaired rows R007.1, R073, R086.6, R101.5, R042.3, R880 and R031.3 each hold three cells. Their clauses end the cell, and code-span pipes are escaped. Closed by: MEDULLA-DURABLE-KERNEL-R086.6
- R-44: C-1 to C-4 and C-6 to C-9 hold against the code and the index. The matrix line of R024.3 names no third-party product. Closed by: MEDULLA-DURABLE-KERNEL-R024.3

## RESP listener enters the served KV methods (MEDULLA-DURABLE-KERNEL-R860.3)

Decision: the RESP listener keeps no store. Every served string command enters the
dispatch through one verified request context built after `AUTH`
(`VerifiedRequestContext::authenticated_resp_actor`, grant `kv:read` and `kv:write`
only, never `kg:*` or `broker:*`), and reaches `KvGet`, `KvPut`, `KvDelete` and `KvCas`.
The principal's private KV scope is the keyspace, so isolation is the engine's own.

Why: one admission and policy path for every wire; one durable store; no second
`kv.redb` with its own physical identity.

Consequences, decided from the north star (one engine, no sync; hard cutover):
- `MULTI`/`EXEC`/`DISCARD` are refused. The served methods commit one key at a time, so
  an atomic multi-command transaction would be a false promise.
- `SET` options (`EX`, `PX`, `NX`, `XX`) are refused; expiry and conditional writes
  have no served KV method.
- `DECR`, `INCRBY`, `MSET`, `SCAN` and `TYPE` are refused rather than half-served.
- The `INCR` retry bound is the registry knob `resp.incr_retry_limit`.
- Request ids start from the process start time in microseconds so the durable mutation
  ledger never sees a repeated idempotency key after a restart.

## Graph change feed over the one CDC feed (R043.100.2, R043.100.3)

- Decision: `OpenGraphSnapshot` and `ReadGraphChanges` read the change feed `CdcHub` already keeps
  for every committed graph write. A second ledger or store would be a second write path and two
  orders of the same commits.
- Decision: a feed's incarnation is minted when the feed is created and again when the graph is
  cleared. A restart creates new feeds. A cursor of an earlier incarnation is stale, never
  silently re-read from the same numbers.
- Decision: the authorization revision is a digest of the agent and the sorted scopes of the
  verified token. No separate revision counter exists; a grant or revocation changes the token
  scopes, so the digest is the revision.
- Decision: an event is withheld when none of its images passes the caller's row-level predicate.
  The page cursor advances past withheld events, so a page never reveals how many were withheld.
- Retention is the retained ring window of the hub; a cursor behind it is `CURSOR_EXPIRED`.
## S3 objects are blobs the native blob methods read (MEDULLA-DURABLE-KERNEL-R860.6)

Decision: the S3 listener stores each object as a blob manifest (content-defined chunks plus
manifest) whose owner scope is the carrier scope of its fixed service principal
`service:s3-api-client`. The object digest and the ETag are the manifest digest. The listener
keeps its bucket and object listing index in its own durable KV store.

Why: the hot-path proof reads an S3 object back through `BlobFetchBegin` and `BlobChunkGet`,
which serve only a manifest owned by the caller's scope. A raw chunk digest with no manifest
was not readable through the served blob methods, so the S3 surface was a second store in
practice. Owning the manifest by the service principal keeps one blob authority with one
ownership rule and needs no new method.

Consequences: an ETag is a manifest digest, not the digest of the bytes; identical bytes still
share one digest. A multipart upload keeps its parts as staged chunks and writes one manifest
at completion.


## Concept ids and lineage edges are tenant-keyed Agent Library rows (MEDULLA-DURABLE-KERNEL-R094.7, R094.7.1)

Decision: `concept_ids` is keyed `(tenant, concept id)` and `concept_lineage_edges` is keyed
`(tenant, superseded, successor)`, both in the Agent Library owner. The served method is
`ConceptLineage` with ops `claim`, `add_edge` and `read`; writes commit through the admitted
pack-write lifecycle (replay identity, staged batch, owner rows, receipt), reads come from one
committed snapshot.

Why: a principal or repository name can exist in two tenants, and a key without the tenant would
let one tenant's claim collide with, or make visible, another's (ISO-OWNER-KEY). The owner already
carries the receipt, replay and outbox rows a durable write needs, so no second store is added.

Decisions made while building:
- The decision to allow a claim or an edge stays in `ConceptPathSet::claim` and
  `ConceptLineage::add_edge`. The adapter loads only the rows those calls need: the two endpoint
  rows, and the edges reachable from the successor (a cycle through a new edge `a -> b` is a path
  `b -> ... -> a`), so the write costs the number of edges touched, as the row requires.
  `ConceptLineage::restore_edge` puts stored edges back without re-checking them; the store only
  ever holds edges `add_edge` accepted.
- Ids travel as text and are parsed by the handler, so a malformed id refuses `CONCEPT_ID_MALFORMED`
  and a path claimed by another repository refuses `CONCEPT_ID_PATH_COLLISION` (the landed
  `ConceptIdError`, given codes), instead of failing the wire decode with an untyped error.
- Authorization reuses `agent:component-write` and `agent:component-read`: the concept store is part
  of the component catalog and no new privilege is introduced.
- `Read` returns the concept and at most `concept_lineage.read_max_successors` (registry knob, default 1024, range [1, 65536]) direct successors with a
  `truncated` flag, so a page is never mistaken for the whole set.
- Re-claiming an id by its owner, and re-adding an edge, return the first stored evidence and write
  nothing new.
- LAYOUT-REGEN needed: the Agent Library layout digest pin in `owner/lineage.rs` is replaced by the
  compiled digest (the foundation commit already declares the predecessor and upgrade).
- WIRE-REGEN needed: `ConceptLineage` is a new method; the wire vectors are refreshed by the gate.
## R871: the served Batch method (decision)

`Batch` is one closed `BatchOperation` set (create-if-absent, compare-and-set, claim-next,
reinforce, and the read `GetNodeProperties`) so every inner operation has exactly one served
method whose scope it needs. The request boundary checks every inner scope (through the policy of
the method each operation stands for) before the handler runs, and the handler validates size and
blobs before the first operation: a refusal writes nothing. The commit is the existing staged
gateway commit, so a read fault inside the batch (a durable-tier error) aborts it whole.
Durable replay, the Raft state machine and the embedded engine run the same
`apply_batch_operations`. The latency budgets are two report groups, because they are two
budgets: `decide/agent_loop` (a served read and write, p99 2 ms) and `decide/agent_loop_batch`
(a served 64-operation batch, p99 10 ms). Wire vectors and the generated Python senders need
the WIRE-REGEN refresh at the gate.

R871 review calls: the operation cap is the registry knob `batch.max_operations` (default 64,
[1, 1024]); the wire crate no longer holds a constant, and `validate_batch` takes the resolved value
from the handler that reads the knobs (KNOB-SWEEP-NOMOVE). Replay never drops a read fault: a
committed batch that faults while replaying is a `ReplayDivergence` (`REPLAY_DIVERGED`), returned by
`durable_apply::apply` and `mutation_apply::apply`; the Raft apply and the embedded engine return it as
their error, and the follower pull loop stops applying rather than advance past history it could not
reproduce. LAYOUT-REGEN is not needed; WIRE-REGEN is (the generated `ServerErrorCode` list).

## R875: census renames of non-lifecycle wire types (decision)

`SyncState` is `SyncStanding` (field `standing`); the `TerminalEventRead` tag is `availability`; the
`ChangeEnvelopeOutcome` tag is `result`; the `SemanticIndexOutcome` tag is `disposition`, because its
`accepted` and `partial` variants already carry a `result` field that an internal tag of the same name
would collide with. The wire words are unchanged; each key is a hard cutover, so the old key no longer
decodes. WIRE-REGEN needed: the generated mirrors in `medulla/generated/models.py` were edited by hand.
- Scheduler settings are registry knobs (DK-R076.2). `GetSchedulerConfig` is the served read of the values in force; a setting changes by restarting with the knob, because no served knob write path exists and a persisted override would be a second store. `load_knobs` validates the whole scheduler policy, so over-subscribed floors refuse at load as `SCHEDULER_CONFIG_INVALID`.
- Admission measures lane load from the live grants (workers per lane) and the durable task queue (`JobStore::ready_count` of family `task.<lane>`); the time source is `ServerState.clock`, so expiry is tested without sleeping.

## Task queue served methods (MEDULLA-DURABLE-KERNEL-R072)
- Decision: the lane a grant names is the queue its worker claims from. A producer enqueues on the lane that serves the work; the engine, not the claim, picks the lane (MEDULLA-PLACEMENT-R002.5), so a claim carries no lane field.
- Decision: a grant id alone never lets a caller act as a worker. The claim and the ack both require the worker to be live and owned by the verified principal, and the claim requires the grant to be live and issued to that worker. Grant ids are derived from the worker and the clock, so ownership is the real check.
- Decision: an ack is tenant-scoped. The job's tenant must equal the verified tenant, or the task is `TASK_ACK_NOT_CLAIMED`, so two tenants that reuse a worker id never act on each other's tasks.
- Decision: the per-tenant lease ceiling is the registry knob `scheduler.task_queue_tenant_max_active`, not an environment variable.
- Decision: the three methods are local-only authority (`LOCAL_ONLY_METHODS`): they commit through the process-local job store and clustered admission refuses them, like the other `jobs.redb` writes.

## One task queue store (MEDULLA-DURABLE-KERNEL-R866)
- Decision: a WorkItem is a graph row, and its claim is a lease property of that row written by the claim arm of `apply_work_item_rows`. It is not a claim table, so the one table family that holds claims on queued work is the jobs store's lease and ready tables. R750's own children (enqueue counts in-flight rows of the graph, refusals, hot path) already describe the row form, so the R866 sentence that routed the dispatch queue through the job store is corrected to say that a WorkItem adds no claim table. Moving WorkItem rows into the job store would give one work row two homes.
- Decision: the static check is the declared-table census of every owner layout. Any table whose name mentions a claim, lease or ready queue must be classified in the test as not holding work claims (with a reason) or live in the jobs layout; a new table that mentions one of those words fails until it is classified. A served enqueue and claim then shows the lease on the job record.

## Downtime scheduler tick (MEDULLA-DURABLE-KERNEL-R101.3)
- Decision: the tick is engine-owned work whose tenant is the commons graph it reads; no request carries a tenant. Leases name tenant `__commons__` and owner `engine:downtime`, and jobs are stamped with that tenant.
- Decision: job types are `dw:JobType` graph facts (with a `dw:ResourceBudget` node reached by `dw:hasBudget`) registered at startup through the served `BatchUpdate` path, so they are durable and replicate. Property keys are the full ontology IRIs, read back with one raw-projection SPARQL `SELECT`; a precondition is a boolean query run as an `ASK` over the same snapshot.
- Decision: the downtime lease draws on one capacity cell `downtime:cpu` (CPU class) created on first use through `UpdateCapacityCell`; its capacity is the window CPU budget (`downtime.window_cpu_permille` times `downtime.tick_secs`). A lease is taken per chosen type before its job is submitted; a denial refuses that tick's submission.
- Decision: the job is submitted on the process job store through two new `JobsApi` seam methods (`register_downtime_intents`, `submit_downtime_job`) implemented by `JobsSeam`, never from `medulla-server` directly; a type's intent is registered as a manual `JobIntent` so `DowntimeJobType.intent` names a registered intent as R101.1 says. The submit is idempotent on a key naming the type and the tick instant.
- Decision: the served read `DowntimeSelections` moves to R101.5, which writes the selection nodes it returns; R101.3 has no selection data to serve. The row text of both rows says so.
- Decision: the in-process last-run map orders ties until R101.5 persists selections; R101.5 replaces it with a read of the newest selection per type.
- Decision: the foreground meter's `ForegroundReading` feeds `ForegroundActivity` of `medulla-jobs`; the meter counts at dispatch entry, so no separate queue exists and `queue_empty` is the absence of a busy second.
- Wire: no wire type is added by this row. The ontology source `core:downtime-work@1` joins the core catalog (66 sources, byte pin recorded).
- Decision: a type that holds an unexpired lease or has a job in flight is not eligible, and budget fit is measured against the window less the budgets of the types that hold a lease. The tick otherwise chose a type whose lease the ledger then refused as exhausted. The order stays priority, then oldest last run, then IRI; in-flight jobs are tracked in process by the job id each submit returned.

## Downtime refusals and the job body (MEDULLA-DURABLE-KERNEL-R101.4, R101.6 groundwork)
- Decision: `DOWNTIME_BUDGET_REQUIRED` and `DOWNTIME_BUDGET_EXHAUSTED` are registered `ServerErrorCode`s. `DowntimeJobType::validate` and `check_budget` (medulla-jobs) carry them; `register_type` is the one registration path and checks the type and the window before it writes any fact.
- Decision: the window check is `SchedulerConfig::validate_downtime_window`; the over-subscription error is the existing `InvalidSchedulerConfig::OversubscribedFloors`. Downtime jobs run in the pool `downtime`; a floor on that lane makes it a foreground lane, and the tick refuses to submit.
- Decision: a downtime job body (`executor_downtime.rs`, dispatched from `execute_claim` on algo family `downtime`) works in slices of at most 100 ms, checkpoints after each, stops at a checkpoint with `DOWNTIME_BUDGET_EXHAUSTED` when its work exceeds its CPU budget, and records the budget it used in its typed result row. The work a slice does is metered wall time: intent-specific steps attach to the slice loop when the intents' own rows land.
- Decision: preemption is observed by the job body at each checkpoint from the foreground meter (a served request within `downtime.idle_quiet_secs` pauses it; the quiet period resuming it), through the explicit `downtime_phase` machine (Working, Paused; events Preempt, Resume) persisted as the checkpoint stage. This bounds the pause by the checkpoint interval, not by the one-second tick, and leaves the job's cancel flag for real cancellations. R101.6's row text is to be updated to say so when its served test lands; `request_cancel_batch` / `resume_batch` are not used for preemption.
- Decision: the served L4 test reads each downtime job's state through `DowntimeSelected.job` (R101.5 (4a)), filled at read time from the job store; a preempted job reads `submitted` with a checkpoint, because `Running` always holds a lease.

## Downtime selections and real work (MEDULLA-DURABLE-KERNEL-R101.5, R101.6)
- Decision: a tick that finds a candidate records its selection as graph facts in the commons graph through the served `BatchUpdate` path (a `dw:Selection` node, one `dw:SelectionEntry` per candidate, and a `dw:SelectionIndex` node); the jobs are submitted first, so a selection never names a job that was not submitted. The jobs store has its own redb, so one batch cannot span the graph write and the job submit; the graph write is the durable path and the jobs are the engine's own idempotent work.
- Decision: the next tick orders types by the newest run in the index node (`lastRun`), replacing the in-process run map; the index also lists the selection ids newest first, so the served read and the pruning need no node enumeration. The cap is `downtime.selections_keep`.
- Decision: a candidate is a type whose window is open at the tick. `window_closed` is recorded only when another type was a candidate, so an idle engine with a closed idle window writes nothing.
- Decision: the served `DowntimeSelections` page is keyed by the selection id (the cursor names the last selection of the page). The selections are graph nodes of the commons graph, not rows of a redb table, so the redb row-scan page of `keyset_page.rs` does not apply; the commons graph holds engine-owned scheduler facts only, so the read is gated by `jobs:read` and reads no tenant row.
- Decision (DK-DOWNTIME-REAL-WORK): a downtime job slice runs the intent's served operation through the one downtime work seam (`DowntimeWork`, installed by the server) and its CPU use is the elapsed time of that work. `live_artifact_refresh` refreshes the commons graph's live artifact with the oldest last attempt through the served `LiveArtifactRefresh` under the engine's downtime identity; an artifact another principal owns is refused `ACCESS_DENIED` by that method and skipped; when no artifact is left the slice reports `drained` and the job ends. `plan_evolution` has no served planning step in the engine (policy evolution records and relates, it never plans), so it is not a registered type; registration refuses any intent without served work as `DOWNTIME_INTENT_UNSERVED`.
- Decision: slice length is `downtime.slice_ms` (default 100); the pause poll period is a tenth of `downtime.preempt_deadline_ms`; both replace constants in the job body.
- Decision: the L4 test widens the window through the registry knob (`--knob downtime.window_cpu_permille=1000` on the server command line, the `extra_args` of the served-test `server` helper), never an environment variable. The generic `MEDULLA_<NAME>` fallback inside `load_knobs` is removed by the knob sweep (KNOB-SWEEP, CONTRACT-R063), not by this row; this test no longer depends on it.
- Decision: a tick submits at most one job per type while an earlier job of that type (policy purpose `downtime:<type iri>`) is not terminal; the selection still names the type, but no lease is taken and no job is submitted for it. Proven by `two_ticks_in_an_open_window_submit_one_job`.
- Open for the gate: the core ontology catalog byte pins (`downtime-work@1`, `state-machines`) and the wire vectors and `schema_digest` for `DowntimeSelections` need a refresh (WIRE-REGEN, LAYOUT-REGEN).
## Job executor: stop reasons, failure codes and the cancel reason (R082.5, R082.7, R082.8)

The executor ends every attempt through one function, `settle_claim`, which both the worker slots and the tests call. The status tick and the lease renewal both derive from the claim's own lease (`min(jobs.status_tick_max_ms, lease_ms / jobs.status_tick_lease_divisor)` (registry knobs, defaults 5000 and 3)), and a stop reason, once set, is not overwritten by a later tick.

A cancelled job needs a reason (`kernel_cancelled`), but `JobState::Cancelled` stores no reason and adding one would change the stored layout. The reason is therefore the closing stage label of the checkpoint the cancelled state already carries (`mark_cancelled_fenced` now takes it), so no upgrade step is needed.

Failure codes are the closed `FAILURE_CODES` set; `record_failure` refuses anything outside it. The terminal failure record drops the checkpoint state blob because that blob is the input payload. A kernel failure is a panicked kernel task; the only way to provoke it deterministically is a `cfg(test)` fault set keyed by job id, which a release build does not contain.

The status-tick ceiling and divisor are the registry knobs `jobs.status_tick_max_ms` (default 5000, range [10, 60000]) and `jobs.status_tick_lease_divisor` (default 3, range [2, 20]), read where the tick is computed and listed in the knob table. Decision-plane thresholds do not apply: these are engine operation limits.

The remote worker claim bounds (R082.10) are the registry knobs `jobs.worker_claim_max_capabilities` (default 64, range [1, 1024]) and `jobs.worker_capability_max_len` (default 128 bytes, range [1, 1024]), read in `handle_worker_claim` and listed in the knob table; the earlier constant is removed (DK-R082.10-CAP-KNOB). The stage input of the served tests is a result whose rows, identity and content digest are computed by the test from the published rules: the Rust test builds it with the engine's own association result constructor over the claimed job, the Python test recomputes the digest from the encoded schema and rows. The Rust test gives the state a redb graph backend because publication commits through the authoritative graph gateway.

The remote worker input refusals carry their own registered codes, declared in the `AnalyticsJob` error contract: `WORKER_CAPABILITIES_INVALID` (claim bounds), `WORKER_CHECKPOINT_INVALID`, `WORKER_FAILURE_CODE_INVALID` and `WORKER_INSTANCE_INVALID`; a publication outside the Publishing state is a `CONFLICT` (R082.10). The L3 and L4 sequence tests assert each code.
## R042.7: engine parity bench gate

Decision: `scripts/engine_parity_bench_gate.py` is a standalone script (the `bench_gate.py` loader reads criterion output, a different artifact, so nothing is shared). It reads `target/engine_parity/records.jsonl`, requires the five workloads of the parity suite (`single_row_commit`, `concurrent_64`, `shards_8`, `bulk_load`, `conflict_heavy`) and refuses with typed codes `BENCH_WORKLOAD_MISSING`, `BENCH_RECORD_INELIGIBLE` (no `host`, `revision` or `data_digest`) and `BENCH_RECORDS_UNREADABLE`. The baseline-regression check (`BENCH_REGRESSION`) belongs to MEDULLA-ENGINE-PARITY-R005.2 and extends this script.

## R035.5: query cancellation

Decision: cancellation uses the pgwire `ConnectionManager`/`ConnectionHandle` mechanism rather than a second token map in `WireSession`: pgwire races every simple and extended statement against the connection's handle, so the running statement future is dropped at its next await and the client sees 57014. One manager lives for the listener (built in `serve_prepared`), the startup handler registers each connection, and `EngineCancelHandler` logs and ignores a pair that matches no connection. Pid is a counter; the secret is 32 random bits from the OS random source (256 bits on protocol 3.2). The long statement the proof needs is `SELECT pg_sleep(<seconds>)`, a Postgres statement handled in `WireSession::execute` before classification (0 to 86400 s, otherwise refused); it awaits, so it is cancellable. The listener builds a fail-closed `PgCompatibilityMatrix` and declares only the surfaces it serves; `EngineCapabilities::wire_features_of` derives `wire_features` from that same matrix (the listener never reports a surface it did not declare), so `Cancellation` shows in the report; the served `EngineCapabilities` method itself is MEDULLA-ENGINE-PARITY-R020.2 and reads it.

## R035.4 and R035.6: EXPLAIN and pooler transaction mode

Decision: plain `EXPLAIN` already reaches the DataFusion planner as a read, so the plan rows (`logical_plan`, `physical_plan`) come from the one planner and nothing is re-implemented. `EXPLAIN ANALYZE` is checked before anything runs: only a statement the classifier calls a read executes, anything else is refused with `FEATURE_NOT_SUPPORTED` (0A000). The read path stages no write, so it is the read-only execution the row names. The summary row carries the wall-clock `elapsed_ms` and the root operator's `output_rows`.

Decision: pooler transaction mode is a closed two-value enum on the session, not a flag; its default is the registry knob `wire.pooler_transaction_mode` and `SET medulla.pooler_mode` overrides it per connection (the owner of a pooler configures its backends this way; no environment variable). Prepared statements are invalidated by a generation counter read at `Parse` and checked at execute and describe, because the protocol library offers no way to enumerate named statements; a stale statement is refused with the typed `PREPARED_STATEMENT_UNKNOWN` (26000), as PostgreSQL does for a missing statement. `DISCARD ALL` returns the graph to the connection's startup database, clears isolation defaults, the copy state and the aborted flag, and keeps the pooling mode. In transaction mode a transaction's end (`COMMIT`, `ROLLBACK`) also advances the generation. `ParameterStatus` and `pg_settings` both take `server_version` from the one function `EngineCapabilities::server_version_of`, which the capability report uses too; there is no second version constant.
Decision: pooler transaction mode is a closed two-value enum on the session, not a flag; its default is the registry knob `wire.pooler_transaction_mode` and `SET medulla.pooler_mode` overrides it per connection (the owner of a pooler configures its backends this way; no environment variable). Prepared statements are invalidated by a generation counter read at `Parse` and checked at execute and describe, because the protocol library offers no way to enumerate named statements; a stale statement is refused with the typed `PREPARED_STATEMENT_UNKNOWN` (26000), as PostgreSQL does for a missing statement. `DISCARD ALL` returns the graph to the connection's startup database, clears isolation defaults, the copy state and the aborted flag, and keeps the pooling mode. In transaction mode a transaction's end (`COMMIT`, `ROLLBACK`) also advances the generation. `ParameterStatus` takes `server_version` from the one constant `WIRE_SERVER_VERSION`, which `pg_settings` reads too.

## R039.4.2: the paired consumption bench seam

Decision: `plan_pair` stays private and the durable shard fixtures stay in the store, so the bench reaches the real three-row transaction through one seam, `control_lease::paired_bench::PairedConsumptionScenario`, compiled only under `test-support` (or `cfg(test)`). The root crate gets the cargo feature `bench-claims` (it enables `medulla-work-store/test-support`) and the `paired_pending_consumption` group runs after the engine scenarios of `redb_write_latency_bench` when that feature is on, so a default or `full` build never carries the seam. Registration goes through the `IssueControlLease` applier and the measured call is the `TransitionControlLease` consumption, committed on a real redb shard. The budget applies to the `redb_commit` commit phase p99 (10 ms); the group also prints the end-to-end and per-phase numbers and fails the process when the commit-phase p99 reaches the budget. Driving the same group through the served path stays possible once ARBORA-A2A-R005.2.1 lands; the seam is not a second path, it is the same applier the served handler calls.

## R038.3: how a namespace declares its durability class

Decision: a declaration is one row of the existing KV table under a reserved namespace that served callers cannot name (a served namespace is always the opaque tenant- and principal-keyed key), so it needs no layout change and no upgrade step, and it commits through the same admitted batch as every KV write. The redeclaration rule is one function, `DurabilityClass::admit_redeclaration`: a class is an attribute that is only ever strengthened, so it has no lifecycle machine; the function is the only writer-side check and returns a typed mismatch naming both classes. An undeclared namespace that already holds rows is treated as `sync`, so acknowledged durable data is never relabelled `ephemeral`. An ephemeral namespace is served from process memory with a process-lifetime version clock seeded from wall time, so a version never repeats across a restart. Wire vectors need a refresh (WIRE-REGEN) for the two new methods; models.py was edited by hand in the same commit.

## R038.100: the deployment profile

Decision: `deployment.profile` is a typed two-value enum, parsed in one place (`DeploymentProfile::parse_declared`) and refused with the registered `DEPLOYMENT_PROFILE_UNKNOWN`; it is deployment topology, so a startup argument is its right home (KNOB-SWEEP category a). The profile never selects a durability class: embedded and served share the one declaration row and the one redeclaration rule, so a class cannot differ between profiles. The embedded engine gains the key-value surface in process (declare, put, get) rather than a second store; it opens the same `kv.redb`. An in-process engine refuses the `served` value and the server binary refuses `embedded`, each with the same registered code, so a profile is never silently reinterpreted.
## R042.2 and R064: benchmark receipts (design calls)

- Both benches write through `benches/common/claim.rs::write_receipt`; the receipt shapes live beside `wire_receipt.rs` in `benches/common/` (`CrossModalCase` in `latency_receipt.rs`, `ShapeBenchCase` in `shape_receipt.rs`, with `latency_stats.rs` and `receipt_fields.rs` shared), so the benches and `tests/bench_claim_cli.rs` share one definition.
- The first nightly run records the p99 target (1.2 times the measured p99) in `benches/receipts/targets.json`; a later run exits non-zero when its p99 exceeds the recorded target. Existing targets are never overwritten.
- R064: parse-per-write is `validate`; the memoized variant is `CompiledPolicy` (every shape parsed once). Adoption needs a p50 win of at least 20 percent; the bench exits non-zero without it, which is the signal to delete the memoized path. Wire-vector refresh is not needed (no wire change).
- Bindings name tests only: the bench targets (shape_validation, hybrid_queries) and the `write_receipt` helper are not test functions, so a test binding to them makes the checker run every bench target with that filter. R064 and R042.2 bind the `tests/bench_claim_cli.rs` receipt tests; the benches stay nightly targets.
R875.2 (work item reply outcomes): the commit and cancel replies answer under `outcome` (`WorkItemCommitOutcome`, `WorkItemCancelOutcome`). Hard cutover, no alias. No stored data needs an upgrade step. The only engine reader of the key is the terminal outbox check at commit time, and it reads the reply that the same commit produced. Committed batch results are kept as opaque bytes and compared byte for byte at recovery, never decoded by key. An idempotent retry of a request committed before the upgrade returns its original bytes, which is the documented operator upgrade boundary.
Decision (EP-R035-LIVE-STATE): the engine has no lock table, so `pg_locks` lists live transaction state: one row per open transaction that holds a write intent (a buffered table or graph write), from the same board. The row text no longer names `lock_recovery.rs`, which only holds poisoned-lock recovery helpers. The relations are registered only on the uncached wire read path (`exec_sql_typed_with_tables_live`), never in a cached context, because process state would go stale in a cache; the served `Method::Sql` path does not offer them rather than offering them empty. `query_start` is rendered as UTC text, not a timestamp column, so the wire encodes it without a second type path. Admin is `IsolationLayer::has_admin_capability` for the verified actor, the check `require_admin_capability` applies; a carrier-scope admin flag is not used because no native SQL login carries it. A write to a view is refused before the classifier, from the statement head, with the typed code `SYSTEM_VIEW_NOT_WRITABLE` mapped to SQLSTATE `42809` in the one table. The surfaces are registered in `listener_matrix` and reported as `WireFeature::PgStatViews` and `WireFeature::PgLocks`; the wire vectors need the WIRE-REGEN refresh because the wire feature list changed. No stored layout changes: LAYOUT-REGEN is not needed.

## R035.2: pg_dump and pg_restore

Decision: the dump client's probes are answered in `crates/medulla-wire/src/pgwire/dump.rs`, matched on the statement text the client sends (one `DumpProbe` per probe, derived from the client's own query strings). The dump client sends every probe as a simple query, so the hook is the simple-query handler, ahead of the session; a statement that is not a probe falls through to the session untouched. The relation, column, index and foreign-key probes read `pg_class`, `pg_attribute`, `pg_index` and `pg_constraint` through the session's authorised read path (the same relations MEDULLA-ENGINE-PARITY-R008.1 serves), so a caller dumps only what its authority can read and nothing is keyed by a bare name. A probe about an object kind the engine has none of (triggers, rules, policies, publications, user types and functions, extensions) is answered with the empty relation, which is the true catalog state.

Decision: the restore side needs no new write path. `pg_restore` replays the classifier's DDL and `COPY ... FROM STDIN`, which commit through `GraphTxn`. The dump file's statement kinds the classifier does not serve (`UNSUPPORTED_RESTORE_FORMS`) are refused with SQLSTATE `0A000` and the code `FEATURE_NOT_SUPPORTED`; a statement the classifier accepts is never intercepted, so a form the engine later serves needs no change here.

Decision: the catalog reports the exact column types, so a dump spells every column from `format_type(atttypid, atttypmod)`. The type oid and modifier come from the stored `ColumnType` (integer, bigint, real, double precision, numeric(p,s), timestamp with and without time zone, uuid, jsonb, bytea, vector(n) and the six array types), the spelling is one function (`format_type_name`) shared by the `format_type` scalar and the dump, and a property test proves each spelling parses back to the same `ColumnType`. `format_type(20, -1)` therefore spells `bigint`, as PostgreSQL does. `NOT NULL` is `!nullable || primary_key`; the dump names the not-null constraint `<table>_<column>_not_null`, the name the client derives itself, so it writes a plain `NOT NULL`. A `SERIAL` column's default is `nextval('public.<table>_<column>_seq'::regclass)`, which the classifier maps back to a serial column on restore. Check constraints are rendered by one function per shape (column check, table check) into the `CHECK (...)` text of `pg_constraint.condef`; a column check restores as a named table check and renders to the same text, so the catalog rows are equal across the round trip.

Decision: the sequence of a serial column is its allocator. It is listed as a `relkind = 'S'` relation with a `pg_sequence` row (`seqlast` is the last issued value) and an automatic `pg_depend` row to its owning column, and it is readable as a one-row relation. A dump file's `CREATE SEQUENCE` and `ALTER SEQUENCE ... OWNED BY` are accepted only when they name the sequence of an existing serial column (anything else goes to the classifier, which refuses it); `setval` moves the allocator through the authorised table path with the `Insert` privilege and only forward, because the allocator value is also the next physical row id and a lower value would overwrite a stored row (typed `SEQUENCE_REWIND`). Stand-alone named sequences (R013.1) have no SQL surface yet and are not part of this dump.

Open item for the gate: `LAYOUT-REGEN` is not needed (no stored layout changed); the dump probes for sequences follow the dump client's `getSequences` shapes (per-sequence form and the all-sequences form) and are verified by the served test with the real client binaries.
## The KV-cache tier ladder keeps one durable copy (MEDULLA-DURABLE-KERNEL-R083.5, R083.6)

- Decision: the cold rung is the namespace `kvcache-blocks` of the `kv` table (the namespace the
  block routes already used), not `kvcache.blocks`. A block's durable copy is that one row; a
  hit keeps the row (a retained cold copy) so a later demotion needs no second write.
- Decision: the `eg_kvcache_cold` table and `RedbColdStore` are removed with the crate's
  `durable` feature and its redb, storage and transaction dependencies. No production code wrote
  the table. The removal is an offline upgrade (`KV_BEFORE_NAMESPACE_COLD`, CQ-ORCH-R810.4):
  lineage row, frozen predecessor digest, one `offline_upgrade!` row, and a retired table
  contract that serves predecessor validation only. The upgrade deletes the table in the same
  commit that bumps the manifest and keeps every `kv` row. A normal open of the old layout is
  refused with `KV_FORMAT_UPGRADE_REQUIRED`.
- Decision: the graph topology arrives with the version bump (`PUT /kv/version/<n>` body
  `{"edges":[[a,b],..]}`) and prefetch neighbors arrive with the GET (`x-medulla-neighbors`).
  Importance derived from the topology lives only in the ladder (`clear_importance`, then
  `apply_importance_scores`) and is never a stored row, so a restart recomputes it at the next
  bump.
- LAYOUT-REGEN needed: the compiled `Kv` layout digest changed. The pin in
  `pinned_layout_digest(Kv)` still holds the predecessor's value; the gate fixer runs the
  digest-printing test and replaces it.
- R099.5: `MultiGraphBatchReport.fanout` (serde default empty, so stored saga results from before the field still decode) holds one `ShardFanoutReport` per sub-batch in request order; the shard tasks return the request index and the report sorts on it, because group order is by shard. A failed sub-batch's code is the registered code in front of its refusal text, or the internal code when the answer carried none. Metrics are `medulla_shard_writer_inflight{shard}` and `medulla_shard_writer_commit_seconds{shard}`, labelled by shard index (bounded by k), recorded around each dispatch. The hand-maintained `models.py` gains `ShardFanoutReport` and `ShardFanoutOutcome`; the wire vectors need a refresh (WIRE-REGEN: `MEDULLA_WRITE_VECTORS=1 cargo test -p medulla-capabilities --test wire_vectors`). The R099.3 cross-tenant case sends the request as a verified caller of another tenant and asserts nothing lands in the graphs and every sub-batch reports a failure.
- R099.4: the decoder returns plain text, so the served arm `multi_graph_batch_update` prefixes every decode refusal with the registered `INVALID_ARGUMENT` code (count over the cap, duplicate or invalid graph identifier); the wire never carried an uncoded refusal before. A failed sub-batch keeps `failed_outcome`'s stable code from R099.5.
- R099.6: the served test sets the shard count through the existing `MEDULLA_REDB_SHARDS` topology variable before the backend opens (as the shard-writer-width test does), seeds 64 graphs of 5,000 nodes, picks one graph per shard from the replies' `shard_index`, and asserts the summed `commit_us` exceeds 1.5 times the request wall time (integer percent arithmetic, no float). The nightly bench `benches/multi_graph_fanout.rs` drives the same served request for 30 samples and asserts p99 under 500 ms.

## Mixed-precision renditions and attention-guided promotion (MEDULLA-DURABLE-KERNEL-R083.9, R042.8)

Grounding: the block routes `block` (`crates/medulla-wire-msg/src/kvcache_http/mod.rs:937`) and `put_block` (`mod.rs:1013`); the route dispatch `handle_authorized` (`mod.rs:787`) with the `fork::route` sub-surface (`mod.rs:795`); `SharedKvStoreBackend::store_block_priced` (`crates/medulla-wire-msg/src/kvcache_http/shared_store.rs:405`), `fetch_with_neighbors` (`shared_store.rs:267`) and `page_in_ranked` (`shared_store.rs:624`, no production caller before this row); the knobs `kvcache.*` (`crates/medulla-server-api-knob-config/src/knob_config.rs:226`); the refusal enum `KvTierError` (`crates/medulla-kvcache/src/contract.rs`); the Python client `RemoteKVConnector` (`medulla/kvcache/connector.py:221`); rows R083.4 to R083.8 and R800.5. The consumer row is SCION-CONNECTOR-CONTROL-R937; its research holds the survey of published techniques.

- Decision: renditions are opaque bytes under `"{hash}~{precision}"`. The engine never quantizes or decodes them, because the accelerator side produces both renditions in one pass and owns the kernel format. The engine keeps only the precision token and the byte length.
- Decision: a low-bit put needs a stored `q8` rendition first. This makes "every low-bit block has a `q8` copy" an invariant of the store, which the accuracy target of the consumer needs.
- Decision: the predictor is a pure function in the leaf crate, not a `Decide` point. It runs once every few decode steps with a 1 ms p99 budget, and its inputs are per-session measurements, not catalog options. A `Decide` round trip would spend the whole budget on dispatch.
- Decision: the score is a moving average of reported attention mass plus fixed sink and recent windows and neighbour expansion. Attention mass concentrates on a few early blocks and the newest blocks, and a block next to a heavy block is often heavy in the next steps. The defaults (alpha 0.5, hysteresis 0.1, radius 1, one sink, two recent) are starting values; R042.8 measures recall and replaces them.
- Decision: session state is in memory and bounded by count and idle time. A restart loses it, and the next report rebuilds it in one step. A stored row would add a write per report for state that is derived.
- Decision: the `q8` home is the engine's HOT rung on the same host. The consumer keeps only a bounded staging buffer for transfers, so the platform has one store of `q8` blocks.
- Alternative: quantize to low-bit inside the engine from the `q8` rendition. Rejected: it couples the engine to the accelerator kernel format and adds a second quantizer.
- Alternative: return rendition bytes inside the plan response. Rejected: a plan of 8 blocks of 16 MiB would exceed the 64 MiB body cap and serialize transfers that the consumer can run in parallel.
- Alternative: a second store for promoted blocks. Rejected by constitution R-I: the ladder already holds every rendition.

## Recallable cold history for the KV-cache tier (MEDULLA-DURABLE-KERNEL-R083.10)

Source: "Fixed Memory, Long Context: Semantic Gravity Fields for Unmodified Language Models", arXiv 2612.17084 (December 2026), https://arxiv.org/abs/2612.17084. The paper replaces a model's KV cache with a fixed-size state laid out per layer as an exact anchor (the system prompt), gist entries (older history merged at coarser resolution), a recalled pool, a bridge and an exact window of recent tokens. It keeps the exact details (values, dates, names) in an on-disk store as text and rebuilds them into attention only when a later turn needs them. It reports resident memory of about 19 MB from 4K to 4M tokens on a 2B model.

Patent caveat. The paper's method is stated to be patent pending, and its code is not released. We do not implement the method and we do not copy its merge. We adopt only the generic architecture, which rests on published, unpatented prior work:

- Re-prefilling cached segments from stored text on demand: CacheBlend (Yao et al., 2024, "CacheBlend: Fast Large Language Model Serving for RAG with Cached Knowledge Fusion", arXiv 2405.16444) and EM-LLM (Fountas et al., 2025, "Human-inspired Episodic Memory for Infinite Context LLMs", ICLR 2025, arXiv 2407.09450).
- Bounded context with an exact head and a recent window: StreamingLLM (Xiao et al., 2024, "Efficient Streaming Language Models with Attention Sinks", ICLR 2024, arXiv 2309.17453), and hierarchical summarisation of older turns.

Grounding: the tier ladder `TieredCache` (`crates/medulla-kvcache/src/tiered.rs`) with `evict` (:657) and `adopt_cold` (:536); the block routes `block` (`crates/medulla-wire-msg/src/kvcache_http/mod.rs:1097`) and `put_block` (:1196); the session tally `charge_session` (:373) of R083.9.4; the headers `KVCACHE_DATA_VERSION_HEADER` and `KVCACHE_REBUILD_COST_HEADER`; the fact record `MemoryRecord` (`crates/medulla-work-types/src/memory.rs:629`) written by the `MemoryRemember` surface (`crates/medulla-h-graph-gateway/src/graph_ops/memory_surface.rs`).

- Decision: the exact details are stored as ordinary engine facts keyed by block hash and graph version, not as a new table. The engine already owns facts, so there is one store (constitution Article VII).
- Decision: the engine returns text and never computes attention. The inference runtime owns the model, so it owns the recompute. This matches the re-prefill step of CacheBlend and EM-LLM, and it keeps medulla out of model code.
- Decision: a block with no record is never retired, so retirement cannot lose content. The session bound retires only recallable blocks and otherwise refuses with the existing `KV_SESSION_BUDGET_EXCEEDED`.
- Decision: the session bound reuses the tally and the knob `kvcache.session_max_bytes` of R083.9.4. The row adds one knob, `kvcache.recall_max_bytes`.
- Decision: accuracy is measured against the full-cache baseline on a planted-detail task at 1 000 000 tokens. The evaluation gates the merge as the organization constitution requires for agent evaluations.
- Alternative: implement the paper's gist merge of older blocks inside the engine. Rejected: the method is patent pending, its code is not released, and the merge needs per-layer model state that only the inference runtime holds. The engine keeps text, which is exact and needs no merge.
- Alternative: a second on-disk store of exact details beside `kv.redb`. Rejected by constitution Article VII: the fact store already holds them.
- Alternative: summarise cold history in the engine. Rejected: a summary loses exact values, dates and names, which is the failure the recall is built to avoid.

## Comparison with portable knowledge packages (row R877)

TrustGraph packages knowledge into context cores that carry triples, embeddings, provenance and source documents between deployments. It also moves whole workspaces as one portable bundle. The nearest existing rows are the offline archive and restore of the whole store (`MEDULLA-DURABLE-KERNEL-R007.1`, `R862`) and the workflow RDF export (`MEDULLA-ORCH-VOCAB-R809`). Neither moves a scoped dataset with its embeddings and documents.

| Capability | Spec row | State |
|---|---|---|
| Move a scoped dataset with triples, embeddings, provenance and documents | `MEDULLA-DURABLE-KERNEL-R877` | New |
| Restore a whole store to a point in time | `MEDULLA-DURABLE-KERNEL-R007.1`, `R862` | Covered |
| Lossless export of workflow RDF | `MEDULLA-ORCH-VOCAB-R809` | Covered |
| Import a connector seed graph by content digest | `MEDULLA-TYPED-PACKS-R104` | Covered |

Decisions. The bundle uses one tar stream with a digest manifest, and no extra store. Export reads the caller's row-projected snapshot, so a bundle never carries a node the caller cannot read. Rejected: bundle export that bypasses row-level security for an admin. An admin who needs the full store uses the offline archive.

## Segmented commit spike (row R879)

Question: does one storage transaction fed by bounded segments keep process memory bounded, or does memory grow with the dirty bytes? The answer decides between one transaction and a staged-segment table with a commit record.

Method: a standalone program on the 247 GiB build host opens the storage engine of the owner store (redb 4.1.0, the version the store links), begins one write transaction, inserts rows of 112 bytes under 12-byte keys in segments of 50,000 rows (each segment built, applied and dropped), reads `VmHWM` from `/proc/self/status` after every segment and after the commit, and commits once. The cache size is a parameter. CPU contention on the host inflates wall time and does not affect RSS.

| Payload | Cache | Peak RSS before commit | Peak RSS after commit | Fill time | Total time | File size |
|---|---|---|---|---|---|---|
| 64 MiB | 64 MiB | 40 MiB | 40 MiB | 2.0 s | 6.7 s | 257 MiB |
| 512 MiB | 64 MiB | 48 MiB | 48 MiB | 16.5 s | 31.8 s | 2,056 MiB |
| 512 MiB | 1,024 MiB | 542 MiB | 547 MiB | 15.6 s | 46.7 s | 2,056 MiB |
| 1,024 MiB | 64 MiB | 59 MiB | 59 MiB | 33.0 s | 76.4 s | 4,096 MiB |

Finding: peak RSS is set by the cache size and does not grow with the payload (48 MiB at 512 MiB and 59 MiB at 1 GiB with a 64 MiB cache; 542 MiB at 512 MiB with a 1 GiB cache, which is the cache filling). Outcome: one transaction fed by a bounded-segment iterator. Atomicity is the transaction's own; recovery and replay need no segment collection. Two cautions: the file grows to about four times the payload for this key and value shape, so the disk budget of a bulk commit is four times the delta; and the engine's cache size must be the configured one (not the library default of 1 GiB) for the bound to hold, which R879.6 measures through the real store.

Decisions. Persist the row delta, not a whole-graph image: persistence already stores the `GraphRowDelta` (`stage_internal_graph`), and the coordinator's `FromMsgpack` after-image is the only image-shaped part of the path. A bulk commit does not use the coordinator's sealed plan, because that plan holds the before and after image and is capped at 256 MiB; undo derives the before rows from the same paged base read. Clustered mode refuses with `RDF_BULK_COMMIT_CLUSTERED_UNSUPPORTED` because the consensus record bound (96 MiB) cannot carry a segment set. Rejected: a staged-segment table with a commit record (needed only if memory grew with the dirty bytes, which it does not); raising any per-write budget (they stay as security bounds and apply per segment).

## History moved from plan.md (2026-11-20)

### R874 machines

The build lanes found no edges or events in the R874 rows. Each row was re-derived from the writers on main.
A field assigned only at construction, or computed from other facts, is not a lifecycle. Those rows are retired.

- `MEDULLA-DURABLE-KERNEL-R874.1` retired: `CertificationFaultSpec.phase` is a fault-injection setting, not a lifecycle.
- `MEDULLA-DURABLE-KERNEL-R874.2` retired: `CommitDescriptor.status` has no production writer, so no machine can be derived.
- `MEDULLA-DURABLE-KERNEL-R874.3` retired: `CommitPhaseTimer.phase` is a metric label, not a lifecycle.
- `MEDULLA-DURABLE-KERNEL-R874.5` retired: `EmbeddingBinding.state` is set only by its constructor.
- `MEDULLA-DURABLE-KERNEL-R874.7` retired: `CoalescerState` is a struct of admission, config and counters, not a lifecycle.
- `MEDULLA-DURABLE-KERNEL-R874.9` retired: `ManagedIndexState` is a classification derived at read time, not a lifecycle.
- `MEDULLA-DURABLE-KERNEL-R874.16` retired: `ProjectionCursor.state` is derived from its watermarks and has no production holder.
- `MEDULLA-DURABLE-KERNEL-R874.19` retired: `StoreReport.status` is an inspection outcome set only by its constructor.
- `MEDULLA-DURABLE-KERNEL-R874.20` retired: `TransactionPhaseSubmission.phase` is a command argument, not a lifecycle.

Resolved rows now list their edge table, single writer and proof tests: R874.4, R874.6, R874.10, R874.13, R874.14, R874.15, R874.17 and R874.18.
Four of them reuse ontology blocks already on main; R874.10, R874.13 and R874.14 add new blocks.
New row R874.21 deletes the orphan `:CommitMachine` and `:ProjectionMachine` blocks left by the retired rows.
The rollup now states the shared budget and benchmark, and its root test is the landed audit machine (R874.12).

### kernel build gaps (misc)

Build lanes stopped on open questions in these rows. Each entry states the decision now in the row.

- `MEDULLA-DURABLE-KERNEL-R028.1.2.1`: a short-term revision is one `RUN_CHECKPOINTS` row. A history list on the WorkItem prunes beyond 64 and never deletes the head. Completion deletes nothing.
- `MEDULLA-DURABLE-KERNEL-R035.2` to `MEDULLA-DURABLE-KERNEL-R035.7`: the listener runs `message_loop::serve_connection`; `process_socket` and `serve_dump_queries` do not exist. Each surface joins one const, `SERVED_OPERATIONAL_SURFACES`.
- `MEDULLA-DURABLE-KERNEL-R035.5`: the wire layer's `ConnectionManager` owns the cancel registry. `EngineCancelHandler` only delegates and logs a miss.
- `MEDULLA-DURABLE-KERNEL-R035.3`: `pg_locks` is served shaped and empty. `lock_recovery.rs` is lock-poison recovery, not a lock table.
- `MEDULLA-DURABLE-KERNEL-R039.5` withdrawn. Reason: contradicts R038.3 and keeps a second copy of durable rows.
- `MEDULLA-DURABLE-KERNEL-R043.101`: the bypass is a static property that R043.102 already refuses. No runtime `MUTATION_ENVELOPE_BYPASS` code exists.
- `MEDULLA-DURABLE-KERNEL-R864` withdrawn. Reason: duplicates the served loop and schedule operations.
- `MEDULLA-DURABLE-KERNEL-R870` withdrawn. Reason: duplicates the path-grant check of MEDULLA-SCM-R007.
- `MEDULLA-DURABLE-KERNEL-R028.4.2`, `MEDULLA-DURABLE-KERNEL-R028.5.4` and `MEDULLA-DURABLE-KERNEL-R039.4.2`: the bench groups live in `benches/redb_write_latency_bench/work_items.rs` over `test_shard::apply` and `run_fixture::seed_claim` (feature `test-support`); the nightly workflow `nightly-work-item-budgets.yml` runs them.

### task-queue lease renewal

Amendment, 2026-11-20. New row `MEDULLA-DURABLE-KERNEL-R072.1` owns the served `TaskQueueRenew`.
Ingest rows R001.12 and R001.14 renew task leases, but main serves only enqueue, claim and ack.
They cited the path-grant row R870 for that, which was wrong. They now depend on R072.1.
Renewal reuses the ack ownership rule and the two ack refusal codes, so no second lease rule exists.

### cold-read latency is measured by a release bench

Amendment, 2026-12-05. `MEDULLA-DURABLE-KERNEL-R086.9` keeps its 5 ms p99 requirement on a 100000-node graph.
The journey test ran in the debug test profile and measured 7.1 ms of CPU for the same read that the release
profile serves well inside the budget, so a latency bound in that test measured the profile, not the engine.
The p99 is now measured by `benches/safe_eviction_cold_read.rs` (served `GetNodeProperties` over an evicted
node, process CPU time per read, non-zero exit past 5 ms). The journey test keeps scope, acknowledgment,
residency, backend outcome, durable cold reads and the restart read.

## R064.1 measured: the SHACL-SPARQL check stays interactive (MEDULLA-DURABLE-KERNEL-R064.1)

- Measurement (release build, `crates/medulla-shacl/benches/sparql_constraint_latency.rs`, build host, 2026-12-07): a machine description of about ten thousand triples (211,080 bytes of Turtle) validates against the two `sh:sparql` constraints in **430.7 ms** and conforms — within the 1 s bound.
- The bound holds because the basic graph pattern is matched through the graph's subject, predicate and object indexes, narrowed by the variables the focus node and earlier patterns already bind: the cost follows the triples the pattern reaches from the focus node, not the size of the data graph. The reports are those of the unindexed evaluation — the same results for the same inputs.
- No CI job runs this bench (`cargo test` does not run benches); the bench is the row's verification and asserts the bound itself.

## Competitive techniques and target derivation (MEDULLA-DURABLE-KERNEL-R078.2, R028.1.4 to R028.1.7, R820.7, R042.9, R890 to R894)

- Time. A specialist memory engine stamps four times per edge and lets a model pick the contradicted edges. Our four stamps sit on nodes and edges and our engine closes intervals by rule. The gap was a unit mismatch between three paths, so the target is a unit gate that stamps through every path and compares orders of magnitude; the 12-digit rule follows from the fact that a seconds value stays under 100,000,000,000 until the year 5138.
- Durable runs. A common orchestration library persists after each step and lets a caller read and branch from a past checkpoint. We already write before and after each effect and fence by lease, which is stronger; the gap is reading, listing and forking retained revisions. A node that restarts from its beginning re-runs the effects it ran before an interrupt; ours journals each effect by key, so it does not. Targets derive from the 64-revision retention: a list reads at most 64 rows, so 10 ms at 64 KiB allows about 150 microseconds per row.
- Delta checkpoints. Writing the full state each step makes bytes grow with state size; sending changed slots and folding in the engine keeps reads unchanged. The 10 percent target follows from one to three of 64 slots changing per step.
- Cold scale. Hosted memory services keep many mostly idle graphs by loading on demand. Ours has the catalog, eviction and cap; the gap is measurement, so the targets come from arithmetic on 1,000,000 graphs: 2 GiB over 1,000,000 graphs is 2,147 bytes each, with 1 KiB for the entry itself.
- One durable unit for graph, vector and blob. Engines that keep vectors in a separate index acknowledge a graph write before the vector is searchable. A delta row committed with the node makes the vector searchable at acknowledgement; the 50 ms target is one group-commit window plus one search.
- Sharding. Engines that shard one graph hold topology on one node. Property sharding keeps topology together and spreads the larger property bytes; with node blobs of 512 bytes and edge blobs of 128 bytes the topology is about 12 percent of resident bytes, so one leader holding the topology and one third of properties lands near 0.12 + 0.88 / 3 = 0.41, under the 45 percent target.
- Receipts. A published number without its measurement is the risk; the table gate removes it.

## Ordered append on the stream log (R896 to R898)

A client asked for an ordered log with compare-and-append, whole batches, repeat-safe sends, cursor reads and a trim of folded entries, and for snapshots by key. The existing records answer most of it.

| Need | Stream log (R869) | Mutation batch and change feed (R043, R043.100.3) | KV (R102.3, R102.4) |
|---|---|---|---|
| Order for one client key | yes, an offset for each stream | no: the order is the commit order of the whole graph | no: keys sort by name |
| Compare on append | **missing** | an expected version for a node, not for a log | for one key only |
| Whole batch | **missing**: one payload for each call | yes | no |
| Repeat-safe send | yes, by operation key | yes | yes |
| Cursor read | yes, but the cost follows the graph (`crates/medulla-core/src/broker.rs`, `stream_read`) | yes, but the retention is 24 hours | by key prefix |
| Trim of chosen entries | **missing**: by count or age | no | by key |
| Snapshot by key with a version | no | no | yes, up to 64 MiB for a value |

So the stream log gets the three missing parts, KV serves the snapshots without a change, and no store is added. The change feed stays what it is: a record of committed graph changes for projections. Its 24 hours of retention and its graph-wide order do not fit a client history that lives for years.

The limits come from the caller: 256 entries for a batch and pages of 1,000 entries. A message costs one resident graph node, so a client keeps its log short with snapshots and the named trim. At about 1 KiB for a node, 250,000 retained messages use about 250 MiB.

## Review

- Author: the medulla-split spec pass (the crate-split path and readiness edits)
- Reviewer: independent-review-split-A
- R-1: The caller chain of R011.2 cited stale lines of `pre_merge_test_module.rs`. The manifest, `EmptyTestSelection` and both tests hold. Closed by: MEDULLA-DURABLE-KERNEL-R011.2
## Latched storage fault and bounded replay store (R884, R885)

## Grounding

- Entry point: owner store write path in `crates/medulla-storage-owner` and the ledger `crates/medulla-server-api/src/request_replay.rs:42` (`MAX_REPLAY_ENTRIES`), `:88` (`prune`), `:153` (`REPLAY_TABLE`).
- Existing rows: `MEDULLA-DURABLE-KERNEL-R006.3` (clean-shutdown marker), `MEDULLA-OBSERVE-R004.2` (readiness machine), `MEDULLA-OBSERVE-R007.6`.
- Failure mode: an I/O error can latch the store files. The engine then keeps running, every authenticated request fails closed, and an unbounded replay file grows large.

## Assumptions

- A-1: the storage layer cannot clear a latch without a reopen. Status: resolved-by-fact the log text of the incident: close and re-open the database.
- A-2: exit is safe because the supervisor restarts the pod. Status: decided D-1. Decision: the row requires a non-zero exit so the restart policy applies.

## Gap sweep

- crud: n/a: the latch is process state
- consumers: MEDULLA-OBSERVE-R007.6 (readiness) and the probe
- config: MEDULLA-DURABLE-KERNEL-R884.1 (deadline knobs) and MEDULLA-DURABLE-KERNEL-R885.1 (retention and cap knobs)
- docs: n/a: the knob guide is generated
- observability: MEDULLA-DURABLE-KERNEL-R884.1 (typed code and one log line)
- security-privacy: MEDULLA-DURABLE-KERNEL-R885.2 (the replay refusal holds no principal data)
- performance: MEDULLA-DURABLE-KERNEL-R885.1 (prune and compaction)
- deploy: MEDULLA-DURABLE-KERNEL-R884.2 (the supervisor restarts the process)
- non-goals: n/a: finding the root cause of the first I/O error is outside the engine

## Contradictions

- same-repo: `R006.3` lets a clean exit skip the recovery scan. R884.2 must skip the marker. Resolution: resolved `MEDULLA-DURABLE-KERNEL-R006.3`.
- cross-repo-index: none found.
- constitution: none found.
- ecosystem-boundaries: none found.

## Alternatives

- Reopen the store inside the process. Rejected: the layer has no safe reopen path while readers hold handles.
- Raise the in-memory cap only. Rejected: the durable file still grows without bound.

## Review

- Author: the native monitoring lane
- Reviewer: pending
## Outbound TLS clients name an aws-lc-rs provider (MEDULLA-DURABLE-KERNEL-R860.8, MEDULLA-DURABLE-KERNEL-R886)

- Decision: aws-lc-rs is the one TLS and crypto backend, with rustls `prefer-post-quantum`. Each
  listener and outbound client names its provider; nothing installs a process-wide default.
- Why: ring has no post-quantum KEM path, and rustls offers the X25519MLKEM768 hybrid only through
  the aws-lc-rs provider. A process-wide default is first-install-wins: before this change the S3,
  blob, iceberg and PostgreSQL wire paths each installed ring, so a client's posture depended on
  which path ran first.
- Shape: the HTTP client library takes a fully built rustls client configuration through
  `ClientBuilder::tls_backend_preconfigured` (its older name `use_preconfigured_tls` is a deprecated
  alias). The object store takes an `HttpConnector`, whose `connect` receives the builder's client
  options, so the connector rebuilds the client the builder would have built on the explicit
  configuration. The natural-language client's HTTP library cannot take a rustls configuration; it
  takes a crypto provider and a root certificate list, so it gets the shared provider and roots.
- Roots: the bundled web PKI roots plus the operator CA file. The platform verifier is not used, so
  trust does not change with the host's certificate store.
- Not kept: the object store's own client shuffles an endpoint's resolved addresses by default.
  That resolver is private to the object store, so the connector uses the HTTP client's resolver
  and connects in resolution order. Every other client option the builders set is kept.
- Iceberg object I/O (R886.5): the catalog's S3 storage builds its HTTP client inside the storage
  dependency, which took no client. The vendored storage crate now takes an injected HTTP client
  and applies it as the operator's client layer, so object reads, writes and credential loading
  go through a client built on the explicit configuration. The vendored storage core built its
  default client whenever an operator was built, and that client needs a process-wide provider,
  so it now builds that default only on the first request sent through it. Both patches are
  recorded in each crate's `PATCHES.md` and are dropped once upstream offers an equivalent.
- One home: the configuration lives in its own leaf crate, below every crate that builds an
  outbound client. The federation crate sits above the SQL crate, so the SQL crate could not
  reach the configuration there.
- Open: the remaining `ureq` clients select ureq's default rustls feature and stay on its bundled
  provider until each one is moved to the shared configuration.
## Hard spend ceiling and exclusive checkouts (rows R867.1, R786.10 to R786.12)

Question: how does a workstream get a spend limit that cannot be passed, and how do two writers share one checkout?

Findings, stated as capabilities and techniques:

- A limit that only raises an alarm is a log line. A limit that is a precondition of admission is a ceiling. The engine already refuses admission against a capacity cell with a fence, so a token cap is one more cell: a run reserves its budget before it is claimed, and the terminal commit replaces the reservation with the measured usage.
- Observed usage is optional on a completion and an absent counter is unknown, never zero. A ceiling that charged unknown as zero would be passed by any run that fails to report. The settle therefore charges the whole reservation when usage is unknown.
- A run may pass its own budget by at most one model step, so the reservation is the run budget plus the largest step. The sum of reservations and settled spend never passes the cap.
- A checkout is a resource of capacity one. The same lease machine that holds a build slot holds it, with a priority that never spends a reserved floor, and a hold by a conductor is the same lease with a longer expiry that its holder releases by fence.

Decisions. No new store, method or machine is added: one resource class, one counter on the cell and one denial variant carry the spend ceiling; one denial field carries the holder of a checkout.
## Work halt (row MEDULLA-DURABLE-KERNEL-R962)

Question: how does one act halt all work, when work is granted by two separate stores?

- The jobs store grants jobs and tasks (`crates/medulla-jobs/src/store.rs`). The graph shard grants work items and capacity (`crates/medulla-work-store/src/redb_store/work_item/claim.rs`, `crates/medulla-resource-store/src/redb_store/capacity_lease.rs`). One transaction can not cover both.
- Decision: each store holds a copy and checks it in the transaction that grants. The raise is reported as held only after the last copy is written. The first commit already refuses in the jobs store.
- Rejected: one flag in memory. A restart loses it, and a grant can commit beside it.
- Rejected: a pause of each schedule and a cancellation of each run. New work can start between two of these steps, and nobody can tell later what the person had paused before.
- The server runs as one server (`MEDULLA-DURABLE-KERNEL-R897`), so no order between servers is needed.
- A refused renewal is the signal for a worker to end. Its last report stays possible, so that a finished effect is not lost.

## Working memory of a model: keeping, handing over and editing state (R083.11 to R083.18)

Sources read on 2027-01-02. The numbers are the authors' own and none was repeated here.

- arXiv 2609.25053 (LatentPort, one author): hand-over of attention KV and the recurrent state from a Qwen3.5 4B model to its 9B
  sibling without reading the prefix again. One direction, one pair of matching shape, 4K tokens teacher forced. Attention KV
  alone left a large gap; the recurrent state and convolution history lowered it. The stated near-native gate failed and free
  generation is not shown.
- arXiv 2608.03893: a linear map between the KV caches of models of one family with equal head shape (Qwen3 14B to 32B and
  others), fitted on a small calibration set; it keeps most of the accuracy on four of six pairs and fails on two.
- arXiv 2609.00891 (CacheBridge): a compact mapper in a serving system, shorter time to first token with comparable task
  success in the authors' agent workload.
- arXiv 2608.30963: translation of KV state across sizes, tokenizers and families; within and across families with uneven
  quality.
- arXiv 2610.07722 (SteerScope): of the activation steering methods tested, none beat a plain prompt when side effects count.
- arXiv 2603.18329 (FaithSteer-BENCH): steering that looks reliable in relaxed tests fails under fixed settings and small
  changes of the instruction.
- The claim of 37 percent fewer output tokens from editing working memory stands only on the project's own page. It is
  unproven and no row depends on it.
- vLLM: the KV connector interface (`KVConnectorBase_V1`) loads and saves KV per layer; its recent source also handles whole
  recurrent state pages and window groups. Hidden states can be written out through an extraction method with an example
  connector (`ExampleHiddenStatesConnector`), which writes one file per request; it is an example, not a serving path. The
  interface offers no translation and no edit of a state.
- The public configuration of Qwen4-35B-A3B has 40 layers: 30 with linear attention (a recurrent state and a convolution
  history with a kernel of 4) and 10 with full attention. For such a model the blocks alone are not a complete state.

Conclusions: keep text as the reference; treat each translator and edit as a measured artifact; compare an edit with a plain
prompt and not only with nothing.

State of R083.11 in the code: no checkpoint record, route or test exists. Present underneath are the block routes with the
model version refusal, the durable block tiers, and an in-memory snapshot surface that pins blocks which are present. That
surface has no end time, no model version, tokenizer or text length, skips absent blocks and does not survive a restart.
