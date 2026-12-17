# MEDULLA-SCM — Tasks

One task per leaf row of `requirements.md`, producer first. Each task names its row; the row holds the files, the caller chain and the proof.

## Tasks

- [ ] T001 [US1] MEDULLA-SCM-R001 Content-addressed blob store
- [ ] T002 [US1] MEDULLA-SCM-R002.1 Structured trailers on a changeset
- [ ] T003 [US2] MEDULLA-SCM-R003.1 Path-set acceptance calls the shared disjoint check
- [ ] T004 [US2] MEDULLA-SCM-R004 Tree materialization by query
- [ ] T005 [US2] MEDULLA-SCM-R005.1 Path history and the history index rows
- [ ] T006 [US2] MEDULLA-SCM-R005.2 Blame
- [ ] T008 [US2] MEDULLA-SCM-R006 Code graph stays live with changesets
- [ ] T009 [US2] MEDULLA-SCM-R007 Path-scoped access control
- [ ] T040 [US2] MEDULLA-SCM-R007.1 Read a principal's path grants
- [ ] T010 [US3] MEDULLA-SCM-R008 Gate verdicts are records
- [ ] T011 [US3] MEDULLA-SCM-R009 Bisect and revert decisions
- [ ] T041 [US3] MEDULLA-SCM-R009.1 RevertChangeset
- [ ] T012 [US2] MEDULLA-SCM-R010 Git import and the git object codec (packfile v2; export function served by R014)
- [ ] T013 [US3] MEDULLA-SCM-R011 Simulation harness
- [ ] T014 [US4] MEDULLA-SCM-R012 Agent principals and run provenance
- [ ] T015 [US5] MEDULLA-SCM-R013.1 Model
- [ ] T016 [US5] MEDULLA-SCM-R013.2 Projection
- [ ] T017 [US5] MEDULLA-SCM-R013.3 Round-trip check
- [ ] T018 [US5] MEDULLA-SCM-R013.4 Wiring: SubmitSymbolEdit
- [ ] T019 [US5] MEDULLA-SCM-R013.5 Refusals
- [ ] T020 [US5] MEDULLA-SCM-R013.6 Evidence
- [ ] T021 [US5] MEDULLA-SCM-R013.7 Hot-path proof
- [ ] T022 [US2] MEDULLA-SCM-R014 Served git export of wants and haves
- [ ] T023 MEDULLA-SCM-R851 Served git ref listing
- [ ] T024 [US2] MEDULLA-SCM-R007.1 Read a principal's path grants.
- [ ] T024 [US2] MEDULLA-SCM-R006.1 Embeddings follow the changeset
- [ ] T025 [US2] MEDULLA-SCM-R006.2 Code graph footprint is bounded by source size
- [ ] T026 [US6] MEDULLA-SCM-R015 The engine executes, schedules and records every declared gate (rollup)
- [ ] T027 [US6] MEDULLA-SCM-R015.1 Gate definitions are graph records
- [ ] T028 [US6] MEDULLA-SCM-R015.2 Native gates run over the graph
- [ ] T029 [US6] MEDULLA-SCM-R015.3 Affected-gate selection from the code graph
- [ ] T030 [US6] MEDULLA-SCM-R015.4 A verdict is reused on identical inputs
- [ ] T031 [US6] MEDULLA-SCM-R015.5 Gate runs fit a declared compute and parallelism budget
- [ ] T032 [US6] MEDULLA-SCM-R015.6 One task state machine for gate runs and every background service
- [ ] T033 [US6] MEDULLA-SCM-R015.7 Tool gates read only their input closure
- [ ] T034 [US6] MEDULLA-SCM-R015.8 Landing mode per branch: gates before or after landing
- [ ] T035 [US6] MEDULLA-SCM-R015.9 Hot-path proof: one changeset, selected gates, reused verdicts
- [ ] T036 [US7] MEDULLA-SCM-R016 Build and release records start from a changeset (rollup)
- [ ] T037 [US7] MEDULLA-SCM-R016.1 A build is a gate with artifact outputs
- [ ] T038 [US7] MEDULLA-SCM-R016.2 A release tags through the mirror and publishes on public CI
- [ ] T039 [US7] MEDULLA-SCM-R016.3 The published artifact matches the engine build
- [ ] T040 [US3] MEDULLA-SCM-R009.1 RevertChangeset restores the tree and is idempotent
- [ ] T042 [US1] MEDULLA-SCM-R852.1 model the subsystem in the planned model file, prove `scm/changeset_identity_is_content` under the pinned toolchain, and wire the bound test. Bound test: `tests/formal/test_changeset_identity.py::test_same_content_is_same_changeset` (planned).
- [ ] T042 [US1] MEDULLA-SCM-R020.1 Draft record and its served methods
- [ ] T043 [US1] MEDULLA-SCM-R020.2 Accept chosen hunks as one changeset
- [ ] T044 [US1] MEDULLA-SCM-R020.3 Preview the impact of a draft without running gates
- [ ] T045 [US1] MEDULLA-SCM-R020.4 Run the native gates over a draft tree
- [ ] T046 [US1] MEDULLA-SCM-R020.5 Read a tree through a draft overlay
