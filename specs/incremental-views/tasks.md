# MEDULLA-INCREMENTAL-VIEWS — Implementation tasks

Governing spec: [spec.md](spec.md). Design: [plan.md](plan.md). Rows: [requirements.md](requirements.md).

Each task line reads `- [ ] T001 [P] [US1] <ID>-R012.4 description`. The task number and the row ID are required.
`[P]` marks a task that may run in parallel. `[US1]` names the user story. Order is producer first. Compile slot: medulla only, one cargo lane host-wide at a time.

## First slice

The first slice is the unblocked frontier: rows whose dependencies are delivered today. It is R001.10, R002.1 to R002.4, R003, R004, R005.1 to R005.5, R006, R007.1 to R007.5 and R008.1 to R008.4. R009, R010 and R012 to R013 wait for MEDULLA-ENGINE-PARITY-R014.1, R014.2 and R015.1. R011.4 to R011.7 depend only on this spec and may start in parallel.

## Current state: bind the shipped kernel

- [ ] T001 [US1] MEDULLA-INCREMENTAL-VIEWS-R001 Plan views are maintained from change deltas (rollup). Check the root test.
- [x] T002 [US1] MEDULLA-INCREMENTAL-VIEWS-R001.1 Signed row deltas. Bind the shipped test.
- [x] T003 [US1] MEDULLA-INCREMENTAL-VIEWS-R001.2 Compile or name the first unsupported op. Bind the shipped test.
- [x] T004 [US1] MEDULLA-INCREMENTAL-VIEWS-R001.3 Membership views equal the executor after every change. Bind the shipped test.
- [x] T005 [US1] MEDULLA-INCREMENTAL-VIEWS-R001.4 Tumbling window aggregates equal the executor. Bind the shipped test.
- [x] T006 [US1] MEDULLA-INCREMENTAL-VIEWS-R001.5 Maintenance cost follows the delta, not the view. Bind the shipped test.
- [x] T007 [US1] MEDULLA-INCREMENTAL-VIEWS-R001.6 Define, change and read are wired. Bind the shipped test.
- [x] T008 [US1] MEDULLA-INCREMENTAL-VIEWS-R001.7 A fallback keeps a typed reason. Bind the shipped test.
- [x] T009 [US1] MEDULLA-INCREMENTAL-VIEWS-R001.8 EXPLAIN reports maintainability. Bind the shipped test.
- [x] T010 [US1] MEDULLA-INCREMENTAL-VIEWS-R001.9 Continuous aggregate queries fold the change feed. Bind the shipped test.
- [ ] T011 [US1] MEDULLA-INCREMENTAL-VIEWS-R001.10 Served hot-path proof for plan views. Implement it with its tests.

## Delta type and oracle

- [ ] T012 [US1] MEDULLA-INCREMENTAL-VIEWS-R002 One weighted delta type for every view family (rollup). Check the root test.
- [ ] T013 [US1] MEDULLA-INCREMENTAL-VIEWS-R002.1 Move and widen the delta type. Implement it with its tests.
- [ ] T014 [US1] MEDULLA-INCREMENTAL-VIEWS-R002.2 Consolidate and refuse overflow. Implement it with its tests.
- [ ] T015 [US1] MEDULLA-INCREMENTAL-VIEWS-R002.3 Wiring: the circuit consolidates before it folds. Implement it with its tests.
- [ ] T016 [US1] MEDULLA-INCREMENTAL-VIEWS-R002.4 Proof: shipped graph behavior is unchanged. Implement it with its tests.
- [ ] T017 [P] [US1] MEDULLA-INCREMENTAL-VIEWS-R003 One differential oracle harness. Implement it with its tests.
- [ ] T018 [US1] MEDULLA-INCREMENTAL-VIEWS-R004 No operator ships without an oracle case. Implement it with its tests.

## Status, restart, budget and verification

- [ ] T019 [US7] MEDULLA-INCREMENTAL-VIEWS-R005 Maintenance state is observable (rollup). Check the root test.
- [ ] T020 [P] [US7] MEDULLA-INCREMENTAL-VIEWS-R005.1 Model: the view status board. Implement it with its tests.
- [ ] T021 [US7] MEDULLA-INCREMENTAL-VIEWS-R005.2 The manager publishes every state change. Implement it with its tests.
- [ ] T022 [US7] MEDULLA-INCREMENTAL-VIEWS-R005.3 System table `medulla_catalog.matviews`. Implement it with its tests.
- [ ] T023 [P] [US7] MEDULLA-INCREMENTAL-VIEWS-R005.4 Prometheus view metrics. Implement it with its tests.
- [ ] T024 [US7] MEDULLA-INCREMENTAL-VIEWS-R005.5 Served proof of the status table. Implement it with its tests.
- [ ] T025 [US1] MEDULLA-INCREMENTAL-VIEWS-R006 Boot restores incremental mode by reseeding. Implement it with its tests.
- [ ] T026 [US4] MEDULLA-INCREMENTAL-VIEWS-R007 Operator state is budgeted and spilled (rollup). Check the root test.
- [ ] T027 [P] [US4] MEDULLA-INCREMENTAL-VIEWS-R007.1 State accounting. Implement it with its tests.
- [ ] T028 [US4] MEDULLA-INCREMENTAL-VIEWS-R007.2 Per-view ceiling demotes. Implement it with its tests.
- [ ] T029 [US4] MEDULLA-INCREMENTAL-VIEWS-R007.3 Spill and reload by least recent change. Implement it with its tests.
- [ ] T030 [US4] MEDULLA-INCREMENTAL-VIEWS-R007.4 Wiring: the store backs the spill. Implement it with its tests.
- [ ] T077 [US4] MEDULLA-INCREMENTAL-VIEWS-R007.4.1 The spill owns no part of the store. Implement it with its tests.
- [ ] T031 [US4] MEDULLA-INCREMENTAL-VIEWS-R007.5 Served proof of budget and spill. Implement it with its tests.
- [ ] T032 [US3] MEDULLA-INCREMENTAL-VIEWS-R008 Sampled shadow verification in production (rollup). Check the root test.
- [ ] T033 [P] [US3] MEDULLA-INCREMENTAL-VIEWS-R008.1 Model: the check schedule. Implement it with its tests.
- [ ] T034 [US3] MEDULLA-INCREMENTAL-VIEWS-R008.2 Compare and demote. Implement it with its tests.
- [x] T035 [US3] MEDULLA-INCREMENTAL-VIEWS-R008.3 Wiring: the check task. Implement it with its tests.
- [x] T036 [US3] MEDULLA-INCREMENTAL-VIEWS-R008.4 Served proof of shadow verification. Implement it with its tests.

## SQL views

- [ ] T037 [US2] MEDULLA-INCREMENTAL-VIEWS-R009 SQL views over one table are maintained in the commit (rollup). Check the root test.
- [x] T038 [P] [US2] MEDULLA-INCREMENTAL-VIEWS-R009.1 Model: the incremental view program. Implement it with its tests.
- [x] T039 [US2] MEDULLA-INCREMENTAL-VIEWS-R009.2 Refusal: name the first unsupported construct. Implement it with its tests.
- [ ] T040 [US2] MEDULLA-INCREMENTAL-VIEWS-R009.3 Behavior: linear maintenance in the commit. Implement it with its tests.
- [ ] T041 [US2] MEDULLA-INCREMENTAL-VIEWS-R009.4 Behavior: grouped exact aggregates. Implement it with its tests.
- [ ] T042 [US2] MEDULLA-INCREMENTAL-VIEWS-R009.5 Wiring: create, skip the stale flag, publish status. Implement it with its tests.
- [ ] T043 [US2] MEDULLA-INCREMENTAL-VIEWS-R009.6 SQL differential oracle. Implement it with its tests.
- [ ] T044 [US2] MEDULLA-INCREMENTAL-VIEWS-R009.7 Served hot-path proof for SQL views. Implement it with its tests.
- [x] T045 [US2] MEDULLA-INCREMENTAL-VIEWS-R009.8 Nightly budget for SQL views. Implement it with its tests.

## View change feed

- [ ] T046 [US5] MEDULLA-INCREMENTAL-VIEWS-R010 View changes ride the one change feed (rollup). Check the root test.
- [ ] T047 [US5] MEDULLA-INCREMENTAL-VIEWS-R010.1 Plan views publish their output delta. Implement it with its tests.
- [ ] T048 [US5] MEDULLA-INCREMENTAL-VIEWS-R010.2 SQL views publish their output delta. Implement it with its tests.
- [ ] T049 [US5] MEDULLA-INCREMENTAL-VIEWS-R010.3 Resume, expiry and snapshot. Implement it with its tests.
- [x] T050 [US5] MEDULLA-INCREMENTAL-VIEWS-R010.4 Served proof and arbora seam. Implement it with its tests.

## Ontology closure

- [ ] T051 [US6] MEDULLA-INCREMENTAL-VIEWS-R011 Ontology closure updates from fact deltas (rollup). Check the root test.
- [x] T052 [US6] MEDULLA-INCREMENTAL-VIEWS-R011.1 Monotone axiom insert is incremental. Bind the shipped test.
- [x] T053 [US6] MEDULLA-INCREMENTAL-VIEWS-R011.2 Writes on opted-in graphs refresh the closure. Bind the shipped test.
- [x] T054 [US6] MEDULLA-INCREMENTAL-VIEWS-R011.3 A retraction never serves a stale entailment. Bind the shipped test.
- [ ] T055 [P] [US6] MEDULLA-INCREMENTAL-VIEWS-R011.4 Model: a reverse index from causes to derived subsumptions. Implement it with its tests.
- [ ] T056 [US6] MEDULLA-INCREMENTAL-VIEWS-R011.5 Behavior: delete and re-derive. Implement it with its tests.
- [ ] T057 [US6] MEDULLA-INCREMENTAL-VIEWS-R011.6 Wiring: the cascade retracts instead of rebuilding. Implement it with its tests.
- [ ] T058 [US6] MEDULLA-INCREMENTAL-VIEWS-R011.7 Hot-path proof for retraction. Implement it with its tests.

## More SQL shapes

- [ ] T059 [US2] MEDULLA-INCREMENTAL-VIEWS-R012 SQL views gain DISTINCT, min and max (rollup). Check the root test.
- [ ] T060 [P] [US2] MEDULLA-INCREMENTAL-VIEWS-R012.1 Model: extreme aggregates and distinct. Implement it with its tests.
- [ ] T061 [US2] MEDULLA-INCREMENTAL-VIEWS-R012.2 Behavior: insert updates, extreme retraction recomputes the group. Implement it with its tests.
- [ ] T062 [US2] MEDULLA-INCREMENTAL-VIEWS-R012.3 Wiring: the compiler accepts them. Implement it with its tests.
- [ ] T063 [US2] MEDULLA-INCREMENTAL-VIEWS-R012.4 Oracle cases. Implement it with its tests.
- [ ] T064 [US2] MEDULLA-INCREMENTAL-VIEWS-R012.5 Served proof. Implement it with its tests.
- [ ] T065 [US2] MEDULLA-INCREMENTAL-VIEWS-R013 SQL views over a two-table inner equi-join (rollup). Check the root test.
- [x] T066 [P] [US2] MEDULLA-INCREMENTAL-VIEWS-R013.1 Model: join program. Implement it with its tests.
- [ ] T067 [US2] MEDULLA-INCREMENTAL-VIEWS-R013.2 Behavior: the join delta from post-commit tables. Implement it with its tests.
- [ ] T068 [US2] MEDULLA-INCREMENTAL-VIEWS-R013.3 Wiring and refusal: the compiler accepts one indexed equi-join. Implement it with its tests.
- [ ] T069 [US2] MEDULLA-INCREMENTAL-VIEWS-R013.4 Oracle case. Implement it with its tests.
- [ ] T070 [US2] MEDULLA-INCREMENTAL-VIEWS-R013.5 Served proof. Implement it with its tests.

## Documentation, release and evidence

- [ ] T071 [P] [US7] MEDULLA-INCREMENTAL-VIEWS-R014 Documentation and quickstart. Implement it with its tests.
- [x] T072 [US7] MEDULLA-INCREMENTAL-VIEWS-R015 Release gate. Implement it with its tests.
- [ ] T073 [US7] MEDULLA-INCREMENTAL-VIEWS-R015 Evidence: reconcile every row against merged code, bound tests and the documentation page.
- [ ] T074 [US7] MEDULLA-INCREMENTAL-VIEWS-R016 Remaining lifecycles are explicit state machines (rollup)
- [x] T075 [US7] MEDULLA-INCREMENTAL-VIEWS-R016.1 Move MaterializationStatus to crates/medulla-types/src/materialization_status_machine.rs with MATERIALIZATION_STATUS_MACHINE (M01-M05), apply, absorbs and result_text; delete ProjectedMaterializationStatus; replace the three materialization sets of IncrementalReasoningIndex with one BTreeMap<String, MaterializationStatus> written only by fire; route the TruthMaintenance writers through its fire; bump REASONING_PROJECTION_VERSION to 5 with a versioned snapshot directory; render wire status with result_text and RECOMPUTE_QUEUED_STATUS; add the MaterializationStatusMachine Turtle block and vocabulary tests
- [ ] T076 [US7] MEDULLA-INCREMENTAL-VIEWS-R016.2 MaterializationManifest/MaterializationPhase state machine: route 4 census findings through MaterializationPhase::apply
- [ ] T3445 [US7] MEDULLA-INCREMENTAL-VIEWS-R018.6 An expired registration is removed by a batch
- [ ] T3448 [US7] MEDULLA-INCREMENTAL-VIEWS-R018.7 The events of a sweep enter the reasoning image in one pass
- [ ] T3458 [US7] MEDULLA-INCREMENTAL-VIEWS-R018.8 Every event names its verified sender, and a caller sends none of the engine
- [ ] T3484 [US7] MEDULLA-INCREMENTAL-VIEWS-R018.9 The enrichment under a policy serves every tenant that the store holds (3.3.7)
- [ ] T3444 [US7] MEDULLA-INCREMENTAL-VIEWS-R018.5 An image ahead of its graph is made again, and a restore removes the images
- [ ] T3443 [US7] MEDULLA-INCREMENTAL-VIEWS-R018.4 A sweep compares the graph it holds with the catalog
- [ ] T3442 [US7] MEDULLA-INCREMENTAL-VIEWS-R018.3 A finished envelope is held to the events of the engine
- [ ] T078 [US1] MEDULLA-INCREMENTAL-VIEWS-R017.1 model the subsystem in the planned model file, prove `iv/incremental_equals_full_recompute` under the pinned toolchain, and wire the bound test. Bound test: `tests/formal/test_incremental_equals_recompute.py::test_incremental_equals_full_recompute` (planned).
  - Files: new: `tests/formal`, new: `tests/formal/test_incremental_equals_recompute.py`, `crates/medulla-exec-incremental/src/incremental/circuit.rs`, `crates/medulla-server-cdc/src/matview/incremental.rs`, `crates/medulla-plan/benches/thresholds.json`; the model file is `formal/models/incremental-views.lean` (new, in the formal tree of MEDULLA-FORMAL-VERIFICATION-R001.1).
  - Types: Lean notation: `def maintain (c : Circuit) (ds : List Delta) : View` (seed then fold `apply_delta`); `def recompute (c : Circuit) (nodes : NodeMap) : View`; `theorem incremental_equals_full_recompute (c : Circuit) (ds : List Delta) : maintain c ds = recompute c (applyAll ds baseNodes)`; formal id `iv/incremental_equals_full_recompute`.
  - Wire: n/a: a proof row adds no method or field.
  - Refusal triggers: FORMAL_CHECK_FAILED: the pinned toolchain reports an error, an unfinished goal or a timeout for the theorem (declared in `crates/medulla-prover/src/proof_check.rs`, new, by MEDULLA-FORMAL-VERIFICATION-R001.1).
  - Machine: n/a: a theorem holds no lifecycle; its stale or current standing is owned by MEDULLA-FORMAL-VERIFICATION-R001.3.
  - Storage: n/a: the model is a source file and the verdict record is owned by MEDULLA-FORMAL-VERIFICATION-R001.3.
  - Flags: no cargo feature; knob `formal.check_timeout_s` default 900, unit seconds, Fixed per deployment; the check runs in the CI job `formal-proofs` of MEDULLA-FORMAL-VERIFICATION-R001.2.
  - Semantics: concurrency: each model file checks in its own runner process and checks of different models run in parallel; idempotency: the same model content and the same toolchain pin give the same verdict; durability: the verdict is recorded by the registry of MEDULLA-FORMAL-VERIFICATION-R001.3 and the check itself writes nothing.
  - Limits: one check stays at or below 900 s wall clock and 8 GiB (8,589,934,592 bytes) resident memory; a check past either bound is killed and refuses FORMAL_CHECK_FAILED with reason `timeout` or `memory`; benchmark `formal/proof_check` records both.
  - Observability: metric `medulla_formal_check_seconds{model,theorem,verdict}` and log line `formal check finished` with `theorem` `iv/incremental_equals_full_recompute` and `verdict` (both new, owned by MEDULLA-FORMAL-VERIFICATION-R001.2); benchmark key `formal/proof_check`.
  - Security: role: the CI runner, which holds no engine scope and no engine credential; the model holds no tenant data, so no tenant is read or written.
  - Out of scope: the prover toolchain pin (MEDULLA-FORMAL-VERIFICATION-R001.1), the touched-proof gate (R001.2), the content-hash registry (R001.3) and the engine code itself.
  - Accept: `pytest tests/formal/test_incremental_equals_recompute.py -k test_incremental_equals_full_recompute`.
  - Docs: n/a: the model and the test carry their own header comments.
- [x] T3485 MEDULLA-INCREMENTAL-VIEWS-R018.1 Rows that replace a graph wake the projection
- [x] T3486 MEDULLA-INCREMENTAL-VIEWS-R018.2 Each creation of a graph has an incarnation of its own
- [ ] T079 [US1] MEDULLA-INCREMENTAL-VIEWS-R018 A commit makes stale what was derived from the rows it changed, and nothing else
