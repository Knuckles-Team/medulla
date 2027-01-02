# MEDULLA-CLUSTER — Implementation tasks

Governing spec: [spec.md](spec.md). Design: [plan.md](plan.md). Rows: [requirements.md](requirements.md).

Each task line reads `- [ ] T001 [P] [US1] <ID>-R012.4 description`. The task number and the row ID are required.
`[P]` marks a task that may run in parallel. `[US1]` names the user story. Order is producer first. Compile slot: medulla only, one cargo lane host-wide at a time.

## Delivery slices

- Slice A (PR 2): kernel, state machine, refusals, knobs, memory bound. No caller changes.
- Slice B (PR 3): caller migration and deletions. The baseline of the old method is recorded in research.md D7 first.
- Slice C (PR 4): online refresh, build off the locks, benchmark acceptance.

The spec itself lands first as PR 1.

## Slice A: kernel

- [ ] T001 [US1] MEDULLA-CLUSTER-R001 One kernel owns centroid training (rollup).
- [ ] T002 [US1] MEDULLA-CLUSTER-R001.1 Module and types.
- [ ] T003 [US1] MEDULLA-CLUSTER-R001.2 Typed refusals.
- [ ] T004 [US1] MEDULLA-CLUSTER-R002 E-means with scaling-law defaults (rollup).
- [ ] T005 [US1] MEDULLA-CLUSTER-R002.1 Scaling law.
- [ ] T006 [US1] MEDULLA-CLUSTER-R002.2 Seeding.
- [ ] T007 [US1] MEDULLA-CLUSTER-R002.3 Mini-batch moving-average update.
- [ ] T008 [US1] MEDULLA-CLUSTER-R002.4 Exact mode.
- [ ] T009 [P] [US1] MEDULLA-CLUSTER-R002.5 Every tunable is a knob.
- [ ] T010 [US1] MEDULLA-CLUSTER-R003 Bit-identical results (rollup).
- [ ] T011 [US1] MEDULLA-CLUSTER-R003.1 Fixed reduction order.
- [ ] T012 [US1] MEDULLA-CLUSTER-R003.2 Thread-count independence.
- [ ] T013 [US2] MEDULLA-CLUSTER-R004 Explicit run state machine (rollup).
- [ ] T014 [US2] MEDULLA-CLUSTER-R004.1 Transition table.
- [ ] T015 [US2] MEDULLA-CLUSTER-R004.2 Every transition is tested.
- [ ] T016 [US2] MEDULLA-CLUSTER-R004.4 Cancellation.
- [ ] T017 [US1] MEDULLA-CLUSTER-R005 Bounded work (rollup).
- [ ] T018 [US1] MEDULLA-CLUSTER-R005.1 Input refusals.
- [ ] T019 [US1] MEDULLA-CLUSTER-R005.2 Step budget.
- [ ] T020 [US1] MEDULLA-CLUSTER-R005.3 Deterministic empty-cluster reseed.
- [ ] T021 [US1] MEDULLA-CLUSTER-R005.4 Too few distinct rows.
- [ ] T022 [US1] MEDULLA-CLUSTER-R006 Bounded training memory (rollup).
- [ ] T023 [US1] MEDULLA-CLUSTER-R006.1 Formula.
- [ ] T024 [US1] MEDULLA-CLUSTER-R006.2 Refuse before allocation.
- [ ] T025 [P] [US1] MEDULLA-CLUSTER-R006.3 Measured peak.
- [ ] T026 [US1] MEDULLA-CLUSTER-R007 Baseline instruction set, native Rust (rollup).
- [ ] T027 [P] [US1] MEDULLA-CLUSTER-R007.1 No compile-time CPU pin, no FFI.
- [ ] T028 [US2] MEDULLA-CLUSTER-R011.3 Bounded compute pool.

## Slice B: callers and deletions

- [ ] T029 [US1] MEDULLA-CLUSTER-R001.3 Wiring: the served data-science method runs the kernel.
- [ ] T030 [US3] MEDULLA-CLUSTER-R008.2 Distance helpers move to the kernel.
- [ ] T031 [US3] MEDULLA-CLUSTER-R008.1 IVF coarse quantizer and PQ codebooks train on the kernel.
- [ ] T032 [US1] MEDULLA-CLUSTER-R003.3 Index codebooks reproduce.
- [ ] T033 [US3] MEDULLA-CLUSTER-R008.3 The accelerator becomes a kernel backend.
- [ ] T034 [US3] MEDULLA-CLUSTER-R008.4 The served data-science method.
- [ ] T035 [US3] MEDULLA-CLUSTER-R008.5 The SQL aggregate and the Python kernel.
- [ ] T036 [US3] MEDULLA-CLUSTER-R008.6 Spectral partitions (MEDULLA-FEDERATED-QUERY-R607.2).
- [ ] T037 [US3] MEDULLA-CLUSTER-R008.7 Mixture-model seeding.
- [ ] T038 [US3] MEDULLA-CLUSTER-R008 Every caller runs on the kernel (rollup).
- [x] T039 [US3] MEDULLA-CLUSTER-R008.8 Sweep for leftovers.
- [ ] T040 [US1] MEDULLA-CLUSTER-R001.4 Proof: only the kernel trains.
- [x] T041 [US1] MEDULLA-CLUSTER-R002.6 Wiring: the engine resolves knobs once per build.
- [ ] T042 [US1] MEDULLA-CLUSTER-R007.2 Runtime-detected wide path.

## Slice C: online refresh, safe build, benchmark

- [ ] T043 [US1] MEDULLA-CLUSTER-R010.1 Bench harness.
- [ ] T044 [US4] MEDULLA-CLUSTER-R009 Online centroid refresh with drift-triggered retrain (rollup).
- [ ] T045 [US4] MEDULLA-CLUSTER-R009.1 Centroid tracker.
- [ ] T046 [US4] MEDULLA-CLUSTER-R009.2 Drift ratio.
- [ ] T047 [US2] MEDULLA-CLUSTER-R011 A build never stalls the engine (rollup).
- [ ] T048 [US2] MEDULLA-CLUSTER-R011.1 Build off the store locks.
- [ ] T049 [US2] MEDULLA-CLUSTER-R011.2 Writer latency bound.
- [ ] T050 [US2] MEDULLA-CLUSTER-R011.4 Shutdown cancels the build.
- [x] T051 [US2] MEDULLA-CLUSTER-R011.5 Readiness does not wait for the build.
- [ ] T052 [US4] MEDULLA-CLUSTER-R009.3 Wiring: ingest feeds the tracker.
- [ ] T053 [US4] MEDULLA-CLUSTER-R009.4 Background retrain, warm start, swap.
- [ ] T054 [US1] MEDULLA-CLUSTER-R010 Benchmark against the current full-batch method (rollup).
- [ ] T055 [US1] MEDULLA-CLUSTER-R010.2 Acceptance thresholds.
- [ ] T3728 [US1] MEDULLA-CLUSTER-R010.3 e-means saves half of the build on every number of cores.
- [x] T057 [US1] MEDULLA-CLUSTER-R004.5 ClusterRun/State state machine: route 4 census findings through State::apply

## Bindings

- [ ] T056 [US5] MEDULLA-CLUSTER-R004.3 Consumer: progress reaches the background-task registry. Provider row `MEDULLA-OBSERVE-R003` is bound in the row; replace the log sink in `activate_one` with the registry adapter when the registry crate lands.
- [ ] T058 [US1] MEDULLA-CLUSTER-R012.1 model the subsystem in the planned model file, prove `clu/connectivity_after_insert_delete` under the pinned toolchain, and wire the bound test. Bound test: `tests/formal/test_clustering_connectivity.py::test_connectivity_is_preserved` (planned).
  - Files: new: `tests/formal`, new: `tests/formal/test_clustering_connectivity.py`, `crates/medulla-ann/src/ivfpq.rs`, `crates/medulla-plan/benches/thresholds.json`; the model file is `formal/models/clustering.lean` (new, in the formal tree of MEDULLA-FORMAL-VERIFICATION-R001.1).
  - Types: Lean notation: `structure Lists where listOf : List Nat; deleted : List Bool`; `def conn (s : Lists) (i j : Nat) : Prop := i < s.listOf.length ∧ j < s.listOf.length ∧ s.deleted[i]? = some false ∧ s.deleted[j]? = some false ∧ s.listOf[i]? = s.listOf[j]?`; `def add (s : Lists) (c : Nat) : Lists` (append `c` and `false`); `def del (s : Lists) (rows : List Nat) : Lists` (set `true` at each row in `rows`); `theorem connectivity_after_insert_delete (s : Lists) (c : Nat) (rows : List Nat) (i j : Nat) : (i < s.listOf.length → j < s.listOf.length → (conn (add s c) i j ↔ conn s i j)) ∧ (i ∉ rows → j ∉ rows → (conn (del s rows) i j ↔ conn s i j))`; formal id `clu/connectivity_after_insert_delete`. The functions it describes are `IvfPq::add` and `IvfPq::delete` in `crates/medulla-ann/src/ivfpq.rs`.
  - Wire: n/a: a proof row adds no method or field. Wire change: no.
  - Refusal triggers: FORMAL_CHECK_FAILED: the pinned toolchain reports an error, an unfinished goal or a timeout for the theorem (declared in `crates/medulla-prover/src/proof_check.rs`, new, by MEDULLA-FORMAL-VERIFICATION-R001.1).
  - Machine: n/a: a theorem holds no lifecycle; its stale or current standing is owned by MEDULLA-FORMAL-VERIFICATION-R001.3.
  - Storage: n/a: the model is a source file and the verdict record is owned by MEDULLA-FORMAL-VERIFICATION-R001.3. Migration: none.
  - Flags: no cargo feature; knob `formal.check_timeout_s` default 900, unit seconds, Fixed per deployment; the check runs in the CI job `formal-proofs` of MEDULLA-FORMAL-VERIFICATION-R001.2.
  - Semantics: concurrency: each model file checks in its own runner process and checks of different models run in parallel; idempotency: the same model content and the same toolchain pin give the same verdict; durability: the verdict is recorded by the registry of MEDULLA-FORMAL-VERIFICATION-R001.3 and the check itself writes nothing.
  - Limits: one check stays at or below 900 s wall clock and 8 GiB (8,589,934,592 bytes) resident memory; a check past either bound is killed and refuses FORMAL_CHECK_FAILED with reason `timeout` or `memory`; benchmark `formal/proof_check` records both.
  - Observability: metric `medulla_formal_check_seconds{model,theorem,verdict}` and log line `formal check finished` with `theorem` `clu/connectivity_after_insert_delete` and `verdict` (both new, owned by MEDULLA-FORMAL-VERIFICATION-R001.2); benchmark key `formal/proof_check`.
  - Security: role: the CI runner, which holds no engine scope and no engine credential; the model holds no tenant data, so no tenant is read or written.
  - Out of scope: the prover toolchain pin (MEDULLA-FORMAL-VERIFICATION-R001.1), the touched-proof gate (R001.2), the content-hash registry (R001.3), connectivity of centroids in feature space (not modelled), and the k-means run itself (MEDULLA-CLUSTER-R002).
  - Docs: n/a: the model and the test carry their own header comments.
  - Accept: `pytest tests/formal/test_clustering_connectivity.py -k test_connectivity_is_preserved`.
- [ ] T059 [US1] MEDULLA-CLUSTER-R012.2 model the subsystem in the planned model file, prove `clu/rebuild_equivalence` under the pinned toolchain, and wire the bound test. Bound test: `tests/formal/test_clustering_rebuild.py::test_rebuild_equals_incremental` (planned).
  - Files: new: `tests/formal`, new: `tests/formal/test_clustering_rebuild.py`, `crates/medulla-ann/src/ivfpq.rs`, `crates/medulla-plan/benches/thresholds.json`; the model file is `formal/models/clustering.lean` (new, in the formal tree of MEDULLA-FORMAL-VERIFICATION-R001.1).
  - Types: Lean notation: `def postingsInc : List Op → Nlist → List (List Nat)` (fold of `Op.add c` pushing the new row ordinal onto list `c`, `Op.del` changing no list); `def postingsRebuild (listOf : List Nat) (nlist : Nat) : List (List Nat)` (one pass over `listOf`, as `IvfPq::rebuild_postings`); `theorem rebuild_equivalence (ops : List Op) (nlist : Nat) (h : ∀ c ∈ cellsOf ops, c < nlist) : postingsInc ops nlist = postingsRebuild (cellsOf ops) nlist`; formal id `clu/rebuild_equivalence`. The functions it describes are `IvfPq::add` and `IvfPq::rebuild_postings` in `crates/medulla-ann/src/ivfpq.rs`. The oracle test of MEDULLA-FORMAL-VERIFICATION-R001.5 additionally compares both paths on 1,000 seeded sequences through the public `IvfPq` API (`postings` and `rebuild_postings`).
  - Wire: n/a: a proof row adds no method or field. Wire change: no.
  - Refusal triggers: FORMAL_CHECK_FAILED: the pinned toolchain reports an error, an unfinished goal or a timeout for the theorem (declared in `crates/medulla-prover/src/proof_check.rs`, new, by MEDULLA-FORMAL-VERIFICATION-R001.1).
  - Machine: n/a: a theorem holds no lifecycle; its stale or current standing is owned by MEDULLA-FORMAL-VERIFICATION-R001.3.
  - Storage: n/a: the model is a source file and the verdict record is owned by MEDULLA-FORMAL-VERIFICATION-R001.3. Migration: none.
  - Flags: no cargo feature; knob `formal.check_timeout_s` default 900, unit seconds, Fixed per deployment; the check runs in the CI job `formal-proofs` of MEDULLA-FORMAL-VERIFICATION-R001.2.
  - Semantics: concurrency: each model file checks in its own runner process and checks of different models run in parallel; idempotency: the same model content and the same toolchain pin give the same verdict; durability: the verdict is recorded by the registry of MEDULLA-FORMAL-VERIFICATION-R001.3 and the check itself writes nothing.
  - Limits: one check stays at or below 900 s wall clock and 8 GiB (8,589,934,592 bytes) resident memory; a check past either bound is killed and refuses FORMAL_CHECK_FAILED with reason `timeout` or `memory`; benchmark `formal/proof_check` records both.
  - Observability: metric `medulla_formal_check_seconds{model,theorem,verdict}` and log line `formal check finished` with `theorem` `clu/rebuild_equivalence` and `verdict` (both new, owned by MEDULLA-FORMAL-VERIFICATION-R001.2); benchmark key `formal/proof_check`.
  - Security: role: the CI runner, which holds no engine scope and no engine credential; the model holds no tenant data, so no tenant is read or written.
  - Out of scope: the prover toolchain pin (MEDULLA-FORMAL-VERIFICATION-R001.1), the touched-proof gate (R001.2), the content-hash registry (R001.3), and equality of the trained centroids across runs (MEDULLA-CLUSTER-R003).
  - Docs: n/a: the model and the test carry their own header comments.
  - Accept: `pytest tests/formal/test_clustering_rebuild.py -k test_rebuild_equals_incremental`.
- [ ] T060 [US1] MEDULLA-CLUSTER-R013 Prove the three children on a cluster of three servers.
- [ ] T061 [US1] MEDULLA-CLUSTER-R013.1 Judge each slice at prepare and store the verdict.
  - Files: `crates/medulla-raft-xshard/src/cross_shard_txn/mod.rs`, new: `crates/medulla-server-cluster-tests/src/split_tests/write_verdicts.rs`.
  - Outcome: No slice must be refused after the commit decision.
  - Refusal triggers: POLICY_DENIED.
  - Release: 3.3.7, before a replicated configuration is accepted.
  - Accept: `cargo test -p medulla-server-cluster-tests a_refused_slice_refuses_the_transaction_at_prepare`.
- [ ] T062 [US1] MEDULLA-CLUSTER-R013.2 Judge a first write before its graph is created.
  - Files: `crates/medulla-raft/src/raft/store/native.rs`, new: `crates/medulla-server-cluster-tests/src/split_tests/write_verdicts.rs`.
  - Outcome: A refused write must not add a graph on any replica.
  - Refusal triggers: POLICY_DENIED.
  - Release: 3.3.7, before a replicated configuration is accepted.
  - Accept: `cargo test -p medulla-server-cluster-tests a_refused_first_write_leaves_no_graph_on_any_replica`.
- [ ] T063 [US1] MEDULLA-CLUSTER-R013.3 Hand the verdict on the writer to each task.
  - Files: `crates/medulla-server-graph/src/dispatch/change_envelope/multi_graph.rs`, new: `crates/medulla-server-cluster-tests/src/split_tests/write_verdicts.rs`.
  - Outcome: Each task must use the verdict of its request.
  - Refusal triggers: POLICY_DENIED.
  - Release: 3.3.7, before a replicated configuration is accepted.
  - Accept: `cargo test -p medulla-server-cluster-tests a_multi_graph_change_keeps_the_verdict_on_its_writer`.
- [ ] T064 [US1] MEDULLA-CLUSTER-R013.4 Carry the removed values in the logged operation.
  - Files: `crates/medulla-server-api/src/mutation_apply.rs`, `crates/medulla-raft/src/raft/store/commit.rs`, `crates/medulla-server-cluster-tests/src/split_tests/write_verdicts.rs`.
  - Outcome: No replica must remove a value that one server would keep.
  - Refusal triggers: POLICY_DENIED.
  - Release: 3.3.7, before a replicated configuration is accepted.
  - Accept: `cargo test -p medulla-server-cluster-tests a_replacing_load_keeps_a_link_the_writer_cannot_see`.
- [ ] T065 [US1] MEDULLA-CLUSTER-R013.5 Judge every durable write before it is replicated.
  - Files: `crates/medulla-server-graph/src/dispatch/graph_pipeline/dispatch_helpers.rs`, `crates/medulla-server-cluster-tests/src/split_tests/write_verdicts.rs`.
  - Outcome: No write must take effect on a replica without the verdict of one server.
  - Refusal triggers: POLICY_DENIED.
  - Release: 3.3.7, before a replicated configuration is accepted.
  - Accept: `cargo test -p medulla-server-cluster-tests no_durable_method_is_proposed_without_a_row_verdict`.
- [ ] T3564 [US1] MEDULLA-CLUSTER-R013.6 Keep the rows of a prepared slice until the decision.
- [ ] T3565 [US1] MEDULLA-CLUSTER-R015 Finish decided transactions after a change of leader.
  - Files: `crates/medulla-raft-xshard/src/cross_shard_txn/mod.rs`, `crates/medulla-server-cluster-tests/src/split_tests/write_verdicts.rs`.
  - Outcome: No write between prepare and commit must be lost.
  - Refusal triggers: GRAPH_REVISION_STALE.
  - Release: 3.3.7, before a replicated configuration is accepted.
  - Accept: `cargo test -p medulla-server-cluster-tests a_prepared_slice_keeps_its_rows_until_the_decision`.
- [ ] T3740 [US1] MEDULLA-CLUSTER-R016 The released server starts, joins and repairs a cluster.
  - Files: `crates/medulla-server/src/server_startup.rs`, `scripts/build_release_server.sh`, `docs/architecture/cluster_deployment.md`, `docs/capabilities.md`, `tests/cluster/test_released_cluster_served.py`.
  - Outcome: Loss of one member of three must lose no acknowledged write.
  - Refusal triggers: NOT_LEADER, STORAGE_UNAVAILABLE.
  - Accept: `pytest tests/cluster/test_released_cluster_served.py -q`.
