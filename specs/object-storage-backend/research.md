# MEDULLA-OBJECT-STORAGE-BACKEND — Research

The plan found no unknown that blocks planning. This file records the grounding, the assumption ledger and the sweeps of the readiness formula.

## Grounding

- Entry point: `crates/medulla-store/src/redb_store/shard.rs:234` (`Shard::open`) admits the setting through `admit_backend_setting` at `shard.rs:1274`.
- Contract: `crates/medulla-storage-backend-spec/src/lib.rs` (`validate`) and `backend_spec.rs:218` (`admit`) decide admission (MEDULLA-OBJECT-STORAGE-BACKEND-R001).
- Contract: `crates/medulla-storage-backend-spec/src/lib.rs` (`from_setting`) parses `MEDULLA_STORAGE_BACKEND`.
- Data store: `crates/medulla-storage/src/owner/lineage.rs:971` (`ALL_LAYOUTS`) and `lineage.rs:1002` (`pinned_layout_digest`) hold the layout lineage (MEDULLA-DURABLE-KERNEL-R003).
- Entry point: `crates/medulla-server/src/server_startup.rs:540` (`attach_configured_object_store`) calls `attach_from_env` (MEDULLA-OBJECT-STORAGE-BACKEND-R002.4).
- Caller: `crates/medulla-persistence/src/object_store_backend/mod.rs:86` (`open_from_env`) and `mod.rs:121` (`attach_from_env`) open, restore and attach the backend.
- Contract: `crates/medulla-persistence/src/object_store_backend/mod.rs:138` (`ObjectStoreOpenRefusal`) maps open refusals to wire codes at `mod.rs:162`.
- Caller: `crates/medulla-persistence/src/object_store_backend/client.rs:69` (`resolve_object_store_client`) builds the one S3 client (MEDULLA-OBJECT-STORAGE-BACKEND-R002.2).
- Caller: `crates/medulla-persistence/src/object_store_backend/mod.rs:350` (`restore_into`) restores the root into the local store (MEDULLA-OBJECT-STORAGE-BACKEND-R002.5).
- Data store: `crates/medulla-storage-recovery/src/object/fetch.rs` (`materialize`) reads a version and compares each segment digest; `fetch.rs:59` maps read refusals to codes.
- Data store: `crates/medulla-storage-recovery/src/object/commit.rs` (`bootstrap`) and `commit.rs:323` (`publish`) write steps 2 to 4 of the commit.
- Caller: `crates/medulla-store/src/redb_store/shard.rs:1015` (`commit_batch`) and `shard.rs:609` (`commit_drain_with`) are the publication seam (MEDULLA-OBJECT-STORAGE-BACKEND-R003.3).
- Contract: `crates/medulla-store/src/redb_store/commit_publish.rs:96` (`CommitPublisher`) and `commit_publish.rs:68` (`BatchSegmentEntry`).
- Caller: `crates/medulla-persistence/src/redb_backend/backend_object_root.rs:21` (`attach_object_store`) gives every shard its publisher.
- Data store: `crates/medulla-persistence/src/redb_backend/backend_object_root.rs:83` (`restore_graph_rows`) restores the row pages.
- Data store: `crates/medulla-storage/src/owner/graph_rows.rs:50` (`visit_graph_scoped_tables`) enumerates the graph-scoped tables.
- Entry point: `src/operator_command.rs:62` (`StoreUpgradeVerb`) holds `GraphCopy` and `Layouts`; `crates/medulla-persistence-ops/src/store_upgrade/graph_copy.rs:121` (`copy_graph`).
- Data store: `crates/medulla-storage-recovery/src/object/archive.rs:168` (`put_segment`) and `archive.rs:324` (`get_segment`) (MEDULLA-OBJECT-STORAGE-BACKEND-R006).
- Caller: `crates/medulla-server/src/server_startup.rs:1013` builds the archive for the archiver of MEDULLA-ENGINE-PARITY-R016.1.
- Entry point: `scripts/object_store_cost_gate.py:22` declares the cost-run codes (MEDULLA-OBJECT-STORAGE-BACKEND-R005).
- Contract: `crates/medulla-types-contract/src/contract/server_error_code.rs` holds `OBJECT_LOCAL_AHEAD` and `server_error_code.rs:177` holds `OBJECT_PUBLISH_STALE`.
- Caller: `medulla/placement.py:35` declares `PLACEMENT_NOT_GRANTED` for the tenant pool check (MEDULLA-PLACEMENT-R611.7).
- Test: `tests/test_object_storage_shared_root.py:36` (`test_open_without_route_refuses`) proves the pool refuses before any fetch.
- Caller: `crates/medulla-storage-recovery/src/object/archive.rs:136` (`write_manifest`) writes the archive manifest with a plain put.
- Test fixture: `tests/_loopback_object_store.py:65` (`LoopbackObjectStore`) and `tests/_loopback_object_store.py:298` (`spawn_object_store_engine`).
- Existing rows: MEDULLA-DURABLE-KERNEL-R003, MEDULLA-DURABLE-KERNEL-R016, MEDULLA-DURABLE-KERNEL-R021, MEDULLA-DURABLE-KERNEL-R042, MEDULLA-DURABLE-KERNEL-R070.
- Existing rows: MEDULLA-PLACEMENT-R611, MEDULLA-PLACEMENT-R611.7, MEDULLA-BRANCH-MERGE-R003, MEDULLA-DECISION-ENGINE-R178.1.
- Consumer rows: MEDULLA-ENGINE-PARITY-R016.1, MEDULLA-ENGINE-PARITY-R016.2, MEDULLA-ENGINE-PARITY-R016.4, MEDULLA-ENGINE-PARITY-R019.2.
- Cross-repo rows: CONN-OBJECTSTORE-MCP-R001 names an external object-store connector; this spec needs none of its rows.

## Assumptions

- A-1: The object store offers create-only puts and conditional puts on a version tag. Status: resolved-by-fact `crates/medulla-storage-recovery/src/object/commit.rs:421`. Decision: the `HEAD` update is the fence, with `PutMode::Update`.
- A-2: Raft stays the only commit authority. Status: decided D-1. Decision: the store layer adds no second consensus.
- A-3: Secrets arrive by reference only. Status: resolved-by-fact `crates/medulla-persistence/src/object_store_backend/client.rs:89`. Decision: each `SecretRef` names one environment variable.
- A-4: Each object-store request has a deadline. Status: decided D-4. Decision: the client builder at `client.rs:112` sets no timeout, so the client default bounds each request.
- A-5: One archiver writes each archive scope. Status: decided D-5. Decision: one engine sets the archive backend for each archive root, because two engines could race the plain manifest put.
- A-6: The admission refusals other than an unknown variant have no wire code. Status: resolved-by-fact `crates/medulla-store/src/redb_store/shard.rs:1278`. Decision: the row lists only the upper-snake codes that the code emits.

## Gap sweep

- crud: MEDULLA-OBJECT-STORAGE-BACKEND-R003.3
- consumers: MEDULLA-OBJECT-STORAGE-BACKEND-R006
- config: MEDULLA-OBJECT-STORAGE-BACKEND-R002.4
- docs: n/a: the spec adds no public document, and `quickstart.md` holds the operator steps
- observability: n/a: every refusal carries a wire code in the startup log, and the rows add no metric
- security-privacy: MEDULLA-OBJECT-STORAGE-BACKEND-R002.2
- performance: MEDULLA-OBJECT-STORAGE-BACKEND-R005
- deploy: MEDULLA-OBJECT-STORAGE-BACKEND-R002.4
- non-goals: n/a: the spec adds no second consensus and no second S3 client, per D-1 and D-2

## Contradictions

- same-repo: C-1, C-2, C-3
- cross-repo-index: none found; the only object-store rows of another repository belong to an external connector
- constitution: C-4, C-5
- ecosystem-boundaries: none found; medulla owns storage and the durable store, and the rows stay in this repository
- C-1: MEDULLA-OBJECT-STORAGE-BACKEND-R004 placed the route check in `ObjectStoreBackend::open`, while MEDULLA-PLACEMENT-R611.7 places it in the tenant pool. Resolution: resolved MEDULLA-OBJECT-STORAGE-BACKEND-R004; the row now names the tenant pool check in `medulla/placement.py`.
- C-2: The negative list of `test-spec.md` said a stale cache discards, while MEDULLA-OBJECT-STORAGE-BACKEND-R003 says it replays. Resolution: resolved MEDULLA-OBJECT-STORAGE-BACKEND-R003; the test-spec line now matches the row.
- C-3: `data-model.md` named a new `manifest.rs` and a batch segment of bare records. Resolution: resolved `crates/medulla-storage-recovery/src/object/fetch.rs`; the data model now names `fetch.rs` and `BatchSegmentEntry`.
- C-4: Constitution article R-III asks each row for a latency budget, a memory budget and a benchmark. Resolution: decided D-3.
- C-5: Constitution article R-II asks for a deadline on every wait. The client sets no explicit timeout. Resolution: decided D-4.

## Decisions

- D-1: Raft stays the commit authority, and the conditional `HEAD` put is the only fence the store layer adds.
- D-2: Object access reuses the `object_store` crate client of the blob store; the spec adds no second S3 client.
- D-3: MEDULLA-OBJECT-STORAGE-BACKEND-R005 is the cost benchmark of the whole backend, and MEDULLA-OBJECT-STORAGE-BACKEND-R003.2 carries its own benchmark. Other rows inherit the R005 budget.
- D-4: The object-store client keeps the default timeouts of the `object_store` crate: 30 seconds per request and 5 seconds to connect. These defaults satisfy R-II. A change to them needs a config row.
- D-5: One engine writes each archive root. The archive manifest stays a plain put, and the overlap check runs inside that one writer. A shared archive root for several engines needs a conditional manifest put and a new row.

## Alternatives

- A second consensus layer in the store. Rejected: Raft already owns commits, and a conditional put gives the atomic publish.
- A full history replay on a cold open. Rejected: a cold node fetches one version closure, and history stays reachable by version.
- A second S3 client type for the backend. Rejected: the blob store and the cold tier already use the `object_store` crate.
- A whole-shard dump as the version-zero snapshot. Rejected: a snapshot holds the row pages of one graph, so one decoder restores snapshots and copies.
- A cost gate in every pull request. Rejected: the gate runs a full cold lifecycle and belongs in the nightly suite.

## Competitive techniques and target derivation (R007, R008)

- Tiered tenants: a specialist hosting engine keeps a tenant's data in object storage while idle and restores it on first touch, so idle cost is the storage price only. R007 states this as one explicit tier machine with a promotion latency budget.
- Promotion budget: a graph of about 8 MiB is one segment-closure fetch of at most 6 requests; at 30 ms per request the network floor is 180 ms, so the 400 ms target leaves 220 ms for verification and restore, and the local target of 150 ms is the restore cost alone.
- Demotion order: the worth function `(hits + 1) x rebuild_cost / bytes` of the existing key-value tier policy ranks graphs the same way it ranks cached pages.
- Cost: monthly storage price per gigabyte plus a per-request and a per-gigabyte egress price give the cost of a cold graph; 1 MiB at 0.023 USD per gigabyte-month is 0.0000225 USD, which fixes the 0.00003 USD target, and one promotion adds 6 requests and 1 MiB of egress, which fixes the 0.00010 USD target.

- MEDULLA-OBJECT-STORAGE-BACKEND-R007: Object storage as the cold tier of an idle graph. Closed by: MEDULLA-OBJECT-STORAGE-BACKEND-R007
- MEDULLA-OBJECT-STORAGE-BACKEND-R008: Cost per graph is measured, not estimated. Closed by: MEDULLA-OBJECT-STORAGE-BACKEND-R008

## Review

- Author: spec-readiness author agent B
- Reviewer: spec-readiness reviewer agent R3
- R-1: R001 cited stale lines and claimed `admit` returns `Unsupported` for `object_store`. `admit` runs `validate` for both variants. Closed by: MEDULLA-OBJECT-STORAGE-BACKEND-R001
- R-2: R001 listed four refusals and omitted `ExternalPlacementForbidden`, the only one with a wire code. Closed by: MEDULLA-OBJECT-STORAGE-BACKEND-R001
- R-3: R002 named `object_store_backend.rs` and `object.rs`, which are module directories. It also cited stale lines, for example `server_startup.rs:419` and `redb_backend.rs:725`. Closed by: MEDULLA-OBJECT-STORAGE-BACKEND-R002
- R-4: R003 and R003.1 carried the stale commit-path lines and file path of R-3. Closed by: MEDULLA-OBJECT-STORAGE-BACKEND-R003
- R-5: R002.2 bound a missing test, `client_resolves_secret_refs_from_the_environment`. It cited `mod.rs:27` for `ObjectStoreOpenRefusal`, which sits at `mod.rs:138`. It claimed the test sets process variables. Closed by: MEDULLA-OBJECT-STORAGE-BACKEND-R002.2
- R-6: R002.4 bound a missing test, `open_from_env_refuses_before_the_listener`. It named the wrong client function. It omitted `EXTERNAL_PLACEMENT_FORBIDDEN`, which `admit` returns. Closed by: MEDULLA-OBJECT-STORAGE-BACKEND-R002.4
- R-7: R002.5 listed `OBJECT_SEAL_KEY_MISSING` in Refuses with no rule text for it. Closed by: MEDULLA-OBJECT-STORAGE-BACKEND-R002.5
- R-8: R002.3 and R003.2 cited stale lines for `StoreUpgradeVerb`, `OperatorCommand::run`, `ALL_LAYOUTS` and `conftest.py`. Closed by: MEDULLA-OBJECT-STORAGE-BACKEND-R002.3
- R-9: R004 placed the route check in `ObjectStoreBackend::open`. The check lives in the Python tenant pool. The row also described an unbuilt fetch fan-out as built. The key stays specified and is marked not yet built. Closed by: MEDULLA-OBJECT-STORAGE-BACKEND-R004
- R-10: C-1 claimed resolution by citing `medulla/placement.py` while R004 still contradicted it. Closed by: MEDULLA-OBJECT-STORAGE-BACKEND-R004
- R-11: The failure-mode cells of R001, R002.4 and R002.5 cited R004 for authz and a fan-out bound. The Rust open path has neither. Closed by: MEDULLA-OBJECT-STORAGE-BACKEND-R002.5
- R-12: A-4 and C-5 cited a deadline at `client.rs:112`, which sets no timeout. The crate default is the only bound. Closed by: decided D-4
- R-13: A-5 stated one archiver per scope as a fact. Two engines on one archive root race the plain manifest put. Closed by: decided D-5
- R-14: R006 bound a missing test, `overlap_and_digest_refuse`. The archive tests are three named cases. Closed by: MEDULLA-OBJECT-STORAGE-BACKEND-R006
- R-15: R005 cited `Cargo.toml:1976` for the `write_coalescer_bench` entry, which is at :2178. Closed by: MEDULLA-OBJECT-STORAGE-BACKEND-R005
