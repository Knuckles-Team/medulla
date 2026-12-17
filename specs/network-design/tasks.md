# MEDULLA-NETWORK-DESIGN — Implementation tasks

Governing spec: [spec.md](spec.md). Design: [plan.md](plan.md). Rows: [requirements.md](requirements.md).

Each task line reads `- [ ] T001 [P] [US1] <ID>-R012.4 description`. Tasks run producer first.

## Phase 1 — first slice: vocabulary, generation, elimination, record

- [ ] T001 [US1] MEDULLA-NETWORK-DESIGN-R001 First slice: a small network for sensor data on a CPU-only device (rollup)
- [ ] T002 [US1] MEDULLA-NETWORK-DESIGN-R001.1 Vocabulary module `network`
- [ ] T003 [US1] MEDULLA-NETWORK-DESIGN-R001.2 Shapes reject a malformed network description or requirement at write time
- [ ] T004 [US1] MEDULLA-NETWORK-DESIGN-R001.3 Building blocks and rules are data
- [ ] T005 [US1] MEDULLA-NETWORK-DESIGN-R001.4 Candidate generation is a pure bounded function
- [ ] T006 [US1] MEDULLA-NETWORK-DESIGN-R001.5 The engine estimates the footprint of a description
- [ ] T007 [US1] MEDULLA-NETWORK-DESIGN-R001.6 Elimination keeps the reason for each dropped candidate
- [ ] T008 [US1] MEDULLA-NETWORK-DESIGN-R001.7 Survivors are ranked by the decision engine
- [ ] T009 [US1] MEDULLA-NETWORK-DESIGN-R001.8 One design record with an explicit lifecycle
- [ ] T010 [US1] MEDULLA-NETWORK-DESIGN-R001.9 One served method designs a network and one records its events
- [ ] T011 [US1] MEDULLA-NETWORK-DESIGN-R001.10 Hot-path proof of the first slice

## Phase 2 — evidence per limit

- [ ] T012 [US1] MEDULLA-NETWORK-DESIGN-R002 Evidence per limit (rollup)
- [ ] T013 [US1] MEDULLA-NETWORK-DESIGN-R002.1 Basis vocabulary and the bases a requirement kind accepts
- [ ] T014 [US1] MEDULLA-NETWORK-DESIGN-R002.2 Claims ride the one evidence path and use fixed wording
- [ ] T015 [US1] MEDULLA-NETWORK-DESIGN-R002.3 A design is final only with its evidence

## Phase 3 — drift and failure outcomes

- [ ] T016 [US1] MEDULLA-NETWORK-DESIGN-R003 The device may differ from its profile (rollup)
- [ ] T017 [US1] MEDULLA-NETWORK-DESIGN-R003.1 The record stores the profile digest and the facts it relied on
- [ ] T018 [US1] MEDULLA-NETWORK-DESIGN-R003.2 Drift supersedes the record and names the differing facts
- [ ] T019 [US1] MEDULLA-NETWORK-DESIGN-R004 Failure outcomes are typed and keep the record honest (rollup)
- [ ] T020 [US1] MEDULLA-NETWORK-DESIGN-R004.1 A missing or late checker leaves the claim unchecked
- [ ] T021 [US1] MEDULLA-NETWORK-DESIGN-R004.2 A trained network below its accuracy bound is eliminated with the measured value
- [ ] T022 [US1] MEDULLA-NETWORK-DESIGN-R004.3 An operator that the device or the checker lacks is a named elimination

## Phase 4 — other device classes and limits

- [ ] T023 [US1] MEDULLA-NETWORK-DESIGN-R005 Beyond the first slice: other device classes and what is out of reach (rollup)
- [ ] T024 [US1] MEDULLA-NETWORK-DESIGN-R005.1 Microcontroller class: fixed-point formats and declared profiles
- [ ] T025 [US1] MEDULLA-NETWORK-DESIGN-R005.2 Phone class: declared profile and tested accuracy
- [ ] T026 [US1] MEDULLA-NETWORK-DESIGN-R005.3 GPU host class: accelerator results are tested, not proved
- [ ] T027 [US1] MEDULLA-NETWORK-DESIGN-R005.4 Networks no one can prove today are eliminated from proof requirements
