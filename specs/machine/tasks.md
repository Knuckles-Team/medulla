# MEDULLA-MACHINE — Implementation tasks

Governing spec: [spec.md](spec.md). Design: [plan.md](plan.md). Rows: [requirements.md](requirements.md).

Each task line reads `- [ ] T001 [P] [US1] <ID>-R012.4 description`. Tasks run producer first.

- [ ] T001 [US1] MEDULLA-MACHINE-R001 One canonical machine class (rollup).
- [ ] T002 [US1] MEDULLA-MACHINE-R001.1 Declare `core:Machine`.
- [ ] T003 [US4] MEDULLA-MACHINE-R003.1 Part classes and properties.
- [ ] T004 [US1] MEDULLA-MACHINE-R004.1 Declare `:observes`.
- [ ] T005 [US2] MEDULLA-MACHINE-R002.1 Key kinds and normalization.
- [ ] T006 [US3] MEDULLA-MACHINE-R005.1 States, events and the edge table.
- [ ] T007 [US1] MEDULLA-MACHINE-R001.2 Retire the old host classes everywhere.
- [ ] T008 [US1] MEDULLA-MACHINE-R001.3 A software server stays a server and core comments name no product.
- [ ] T009 [US1] MEDULLA-MACHINE-R001.4 Telemetry binds host names to `core:Machine`.
- [ ] T010 [US2] MEDULLA-MACHINE-R002.2 Key preference and IRI derivation.
- [ ] T011 [US2] MEDULLA-MACHINE-R002.3 The machine shape.
- [ ] T012 [US4] MEDULLA-MACHINE-R003.2 Part shapes.
- [ ] T013 [US4] MEDULLA-MACHINE-R003.3 Retire the duplicate part classes.
- [ ] T014 [US1] MEDULLA-MACHINE-R004.2 Probe snapshot class.
- [ ] T015 [US3] MEDULLA-MACHINE-R005.2 Evidence facts, guards and event derivation.
- [ ] T016 [US3] MEDULLA-MACHINE-R005.3 One transition function and typed refusal.
- [ ] T017 [US3] MEDULLA-MACHINE-R005.4 Ontology mirror.
- [ ] T018 [US3] MEDULLA-MACHINE-R005.5 Lifecycle state and transition record as data.
- [ ] T019 [US5] MEDULLA-MACHINE-R006.1 Hosts file types and validation.
- [ ] T020 [US5] MEDULLA-MACHINE-R006.3 Record set and canonical form.
- [ ] T021 [US5] MEDULLA-MACHINE-R006.2 Normalized hosts.
- [ ] T022 [US5] MEDULLA-MACHINE-R006.4 Ingest through `SourceIngest`.
- [ ] T023 [US2] MEDULLA-MACHINE-R007 Pure functions in the Python wheel.
- [ ] T024 [US2] MEDULLA-MACHINE-R002 Stable machine identity (rollup).
- [ ] T025 [US4] MEDULLA-MACHINE-R003 Generic hardware parts (rollup).
- [ ] T026 [US1] MEDULLA-MACHINE-R004 The `observes` link (rollup).
- [ ] T027 [US3] MEDULLA-MACHINE-R005 Host lifecycle machine (rollup).
- [ ] T028 [US5] MEDULLA-MACHINE-R006 Inventory record schema and ingest (rollup).
- [ ] T029 [US1] MEDULLA-MACHINE-R008 Wiring.
- [ ] T030 [US1] MEDULLA-MACHINE-R009 Hot-path proof and competency question.
- [ ] T031 [US2] MEDULLA-MACHINE-R002.4 Key anchor id.
- [ ] T032 [US1] MEDULLA-MACHINE-R004.3 Machine key anchor.
- [ ] T033 MEDULLA-MACHINE-R010 Machine pressure observations
- [ ] T034 [US1] MEDULLA-MACHINE-R004.4 Map the monitoring records onto the probe snapshot shape through :observes. Bound to crates/medulla-core/tests/machine_vocab.rs::monitoring_records_satisfy_the_probe_snapshot_shape.
- [ ] T034 [US1] MEDULLA-MACHINE-R012 A host declares what it may run (rollup).
- [ ] T035 [US1] MEDULLA-MACHINE-R012.1 Hosts file keys `substrate` and `environments`.
- [ ] T036 [US1] MEDULLA-MACHINE-R012.2 The machine record carries the declarations as facts.
- [ ] T037 [US1] MEDULLA-MACHINE-R012.3 Competency question: which hosts may run a production instance, and on what substrate.

## Device capability profile

- [ ] T035 [US1] MEDULLA-MACHINE-R011 Device capability profile (rollup)
- [ ] T036 [US1] MEDULLA-MACHINE-R011.1 Profile classes, properties and shapes
- [ ] T037 [US1] MEDULLA-MACHINE-R011.2 A probe derives the profile
- [ ] T038 [US1] MEDULLA-MACHINE-R011.3 A changed profile is a new digest and wakes the drift check
- [ ] T039 [US1] MEDULLA-MACHINE-R011.4 A declared profile for devices that cannot be probed
