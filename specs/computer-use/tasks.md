# MEDULLA-COMPUTER-USE — Implementation tasks

Governing spec: [spec.md](spec.md). Design: [plan.md](plan.md). Rows: [requirements.md](requirements.md).

- [ ] T001 [US1] MEDULLA-COMPUTER-USE-R001.1 state the observe-phase caps of the evidence path (p50 270 ms, p95 300 ms) in the row and add the bound measurement test that drives the observe phase through the evidence path and fails above the caps.
- [ ] T002 [US1] MEDULLA-COMPUTER-USE-R001.2 state the act-phase caps of the evidence path (p50 100 ms, p95 105 ms) in the row and add the bound measurement test that drives the act phase through the evidence path and fails above the caps.
- [ ] T003 [US1] MEDULLA-COMPUTER-USE-R001.3 state the verify-phase caps of the evidence path (p50 10 ms, p95 10 ms) in the row and add the bound measurement test that drives the verify phase through the evidence path and fails above the caps.
- [ ] T004 [US1] MEDULLA-COMPUTER-USE-R001.4 state the decide-phase budget of the evidence path (p50 6200 ms, p95 12100 ms, no-regression ceiling) in the row and add the bound measurement test that times the decide phase with the evidence path enabled and fails above the budget.
- [ ] T005 [US1] MEDULLA-COMPUTER-USE-R001.5 add the observation entry: the entry types in the new work-types module, the `:Observation` record class in the new ontology module, the served append method variant and its gateway-routed handler, and the bound test that reads the entry back with its state id and provenance.
- [ ] T006 [US1] MEDULLA-COMPUTER-USE-R001.6 add the action entry: the `:Action` record class, the state-id and approval-marker fields, and the bound test that reads the entry back with its state id, marker and outcome.
- [ ] T007 [US1] MEDULLA-COMPUTER-USE-R001.7 add the approval entry: the `:Approval` record class, the decision fields as the approval state machine emits them, the seam contract, and the bound test that reads the entry back with its decision and gated action.
- [ ] T008 [US1] MEDULLA-COMPUTER-USE-R001.8 wire the query answers: the session, state-id and approval joins over the record classes through the existing query path, and the bound test that answers the three questions and proves the scope boundary.
- [ ] T009 [US1] MEDULLA-COMPUTER-USE-R001.9 add the write-path admission: the provenance, envelope and sequence checks with their refusal codes, the dedup rule, the sealed registration of the record classes, and the bound test that proves the append-only behaviour.
