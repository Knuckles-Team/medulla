# MEDULLA-BRANCH-MERGE — Tasks

One task per leaf row of `requirements.md`, producer first: the branch model (US1) precedes the writes, reads and merge rows that use it. Each task names its row; the row holds the files, the caller chain and the proof. Rows that edit `crates/medulla-handler-graph-branch/src/graph_ops/branch.rs` run in series.

## Tasks

- [ ] T001 [US1] MEDULLA-BRANCH-MERGE-R001 Typed branch model and CreateBranch
- [x] T0021 [US1] MEDULLA-BRANCH-MERGE-R002.1 Typed branch-slice model for branch-scoped mutations
- [x] T002 [US1] MEDULLA-BRANCH-MERGE-R002 Branch-scoped mutations on one commit chain
- [ ] T3459 [US1] MEDULLA-BRANCH-MERGE-R002.2 A branch takes a closed list of writes
- [x] T003 [US2] MEDULLA-BRANCH-MERGE-R006 Branch diff and time-travel reads
- [x] T004 [US3] MEDULLA-BRANCH-MERGE-R003 Merge base and fast-forward
- [ ] T005 [P] [US3] MEDULLA-BRANCH-MERGE-R008 Line-level three-way merge for file blobs
- [ ] T006 [US3] MEDULLA-BRANCH-MERGE-R004 Entity-level three-way merge
- [x] T007 [US4] MEDULLA-BRANCH-MERGE-R005 Epistemic conflict resolution
- [x] T008 [US3] MEDULLA-BRANCH-MERGE-R007 Atomic merge publication
- [ ] T0081 [US3] MEDULLA-BRANCH-MERGE-R007 Fast-forward publishes data and history; delete `BranchRegistry::fast_forward`
- [x] T0082 [US3] MEDULLA-BRANCH-MERGE-R005 Seed the `resolve_conflict.feature_schema` component (`ensure_conflict_feature_schema`); register `CONFLICT_DECIDER_MISSING` and `CONFLICT_SCHEMA_MISSING`
- [ ] T0083 [US3] MEDULLA-BRANCH-MERGE-R007 Retry-safe two-commit apply, property removals, main target, `BRANCH_PAYLOAD_UNREPLAYABLE`
- [ ] T009 [US3] MEDULLA-BRANCH-MERGE-R009 Landing policy check at merge publish
- [ ] T010 [US3] MEDULLA-BRANCH-MERGE-R010 Line-granularity file merge for source changesets
- [x] T3542 [US1] MEDULLA-BRANCH-MERGE-R012 Keep the edges that main changed when a branch is merged
- [ ] T3565 [US1] MEDULLA-BRANCH-MERGE-R012.1 Compare a branch with what main held at its cut.
  - Files: `crates/medulla-handler-graph-branch/src/graph_ops/branch/basis.rs`, `tests/identity/test_branch_edges_served.py`.
  - Outcome: An edge that main removed before the first write of the branch must stay removed.
  - Refusal triggers: none.
  - Release: 3.3.7.
  - Accept: `pytest tests/identity/test_branch_edges_served.py -k test_an_edge_removed_before_the_first_write_of_the_branch_is_a_conflict`.
- [ ] T084 [US1] MEDULLA-BRANCH-MERGE-R011.1 model the subsystem in the planned model file, prove `bm/merge_laws` under the pinned toolchain, and wire the bound test. Bound test: `tests/formal/test_merge_laws.py::test_merge_laws_hold` (planned).
  - Files: new: `tests/formal`, new: `tests/formal/test_merge_laws.py`, `crates/medulla-mutation-types/src/branch.rs`, `crates/medulla-handler-graph-branch/src/graph_ops/branch/merge.rs`, `crates/medulla-plan/benches/thresholds.json`; the model file is `formal/models/branch-merge.lean` (new, in the formal tree of MEDULLA-FORMAL-VERIFICATION-R001.1).
  - Types: Lean notation: `def merge (a b : Changeset) : Changeset` over the changeset algebra of `merge_entities`; `theorem merge_laws (a b c : Changeset) : merge a (merge b c) = merge (merge a b) c ∧ merge a b = merge b a ∧ merge a a = a`; formal id `bm/merge_laws`.
  - Wire: n/a: a proof row adds no method or field.
  - Refusal triggers: FORMAL_CHECK_FAILED: the pinned toolchain reports an error, an unfinished goal or a timeout for the theorem (declared in `crates/medulla-prover/src/proof_check.rs`, new, by MEDULLA-FORMAL-VERIFICATION-R001.1).
  - Machine: n/a: a theorem holds no lifecycle; its stale or current standing is owned by MEDULLA-FORMAL-VERIFICATION-R001.3.
  - Storage: n/a: the model is a source file and the verdict record is owned by MEDULLA-FORMAL-VERIFICATION-R001.3.
  - Flags: no cargo feature; knob `formal.check_timeout_s` default 900, unit seconds, Fixed per deployment; the check runs in the CI job `formal-proofs` of MEDULLA-FORMAL-VERIFICATION-R001.2.
  - Semantics: concurrency: each model file checks in its own runner process and checks of different models run in parallel; idempotency: the same model content and the same toolchain pin give the same verdict; durability: the verdict is recorded by the registry of MEDULLA-FORMAL-VERIFICATION-R001.3 and the check itself writes nothing.
  - Limits: one check stays at or below 900 s wall clock and 8 GiB (8,589,934,592 bytes) resident memory; a check past either bound is killed and refuses FORMAL_CHECK_FAILED with reason `timeout` or `memory`; benchmark `formal/proof_check` records both.
  - Observability: metric `medulla_formal_check_seconds{model,theorem,verdict}` and log line `formal check finished` with `theorem` `bm/merge_laws` and `verdict` (both new, owned by MEDULLA-FORMAL-VERIFICATION-R001.2); benchmark key `formal/proof_check`.
  - Security: role: the CI runner, which holds no engine scope and no engine credential; the model holds no tenant data, so no tenant is read or written.
  - Out of scope: the prover toolchain pin (MEDULLA-FORMAL-VERIFICATION-R001.1), the touched-proof gate (R001.2), the content-hash registry (R001.3) and the engine code itself.
  - Accept: `pytest tests/formal/test_merge_laws.py -k test_merge_laws_hold`.
  - Docs: n/a: the model and the test carry their own header comments.
- [ ] T085 [US1] MEDULLA-BRANCH-MERGE-R011.2 model the subsystem in the planned model file, prove `bm/conflict_completeness` under the pinned toolchain, and wire the bound test. Bound test: `tests/formal/test_conflict_completeness.py::test_every_conflict_is_reported` (planned).
  - Files: new: `tests/formal`, new: `tests/formal/test_conflict_completeness.py`, `crates/medulla-mutation-types/src/branch.rs`, `crates/medulla-handler-graph-branch/src/graph_ops/branch/merge.rs`, `crates/medulla-plan/benches/thresholds.json`; the model file is `formal/models/branch-merge.lean` (new, in the formal tree of MEDULLA-FORMAL-VERIFICATION-R001.1).
  - Types: Lean notation: `def conflicts (x y : Change) : Prop` (two changes of one entity key with different values against the base); `def reported (m : MergePlan) : Set (Change × Change)`; `theorem conflict_completeness (x y : Change) : conflicts x y ↔ (x, y) ∈ reported (plan x y)`; formal id `bm/conflict_completeness`.
  - Wire: n/a: a proof row adds no method or field.
  - Refusal triggers: FORMAL_CHECK_FAILED: the pinned toolchain reports an error, an unfinished goal or a timeout for the theorem (declared in `crates/medulla-prover/src/proof_check.rs`, new, by MEDULLA-FORMAL-VERIFICATION-R001.1).
  - Machine: n/a: a theorem holds no lifecycle; its stale or current standing is owned by MEDULLA-FORMAL-VERIFICATION-R001.3.
  - Storage: n/a: the model is a source file and the verdict record is owned by MEDULLA-FORMAL-VERIFICATION-R001.3.
  - Flags: no cargo feature; knob `formal.check_timeout_s` default 900, unit seconds, Fixed per deployment; the check runs in the CI job `formal-proofs` of MEDULLA-FORMAL-VERIFICATION-R001.2.
  - Semantics: concurrency: each model file checks in its own runner process and checks of different models run in parallel; idempotency: the same model content and the same toolchain pin give the same verdict; durability: the verdict is recorded by the registry of MEDULLA-FORMAL-VERIFICATION-R001.3 and the check itself writes nothing.
  - Limits: one check stays at or below 900 s wall clock and 8 GiB (8,589,934,592 bytes) resident memory; a check past either bound is killed and refuses FORMAL_CHECK_FAILED with reason `timeout` or `memory`; benchmark `formal/proof_check` records both.
  - Observability: metric `medulla_formal_check_seconds{model,theorem,verdict}` and log line `formal check finished` with `theorem` `bm/conflict_completeness` and `verdict` (both new, owned by MEDULLA-FORMAL-VERIFICATION-R001.2); benchmark key `formal/proof_check`.
  - Security: role: the CI runner, which holds no engine scope and no engine credential; the model holds no tenant data, so no tenant is read or written.
  - Out of scope: the prover toolchain pin (MEDULLA-FORMAL-VERIFICATION-R001.1), the touched-proof gate (R001.2), the content-hash registry (R001.3) and the engine code itself.
  - Accept: `pytest tests/formal/test_conflict_completeness.py -k test_every_conflict_is_reported`.
  - Docs: n/a: the model and the test carry their own header comments.
