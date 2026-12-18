# MEDULLA-CQ-RESEARCH tasks

- [ ] T001 [P] [US1] MEDULLA-CQ-RESEARCH-R001.1 Add the research terms to research-v1.ttl
- [ ] T002 [US1] MEDULLA-CQ-RESEARCH-R001.2 Add the claim-discipline shapes to research-v1.shapes.ttl (depends T001)
- [ ] T003 [US1] MEDULLA-CQ-RESEARCH-R001.3 Load the research ontology at bootstrap (depends T001, T002)
- [ ] T004 [P] [US1] MEDULLA-CQ-RESEARCH-R002.1 Add the ResearchEvidenceReport model and its refusals (depends T001)
- [ ] T005 [US2] MEDULLA-CQ-RESEARCH-R002.2 Assemble the report deterministically from ingested facts (depends T004)
- [ ] T006 [P] [US1] MEDULLA-CQ-RESEARCH-R005 Source-authority seed for the research concepts (depends T001)
- [ ] T007 [P] [US2] MEDULLA-CQ-RESEARCH-R006 Class-only question fixtures (depends T001, T006)
- [ ] T008 [US1] MEDULLA-CQ-RESEARCH-R003 Serve the five research questions (depends T005, T006, T007)
- [ ] T009 [US3] MEDULLA-CQ-RESEARCH-R004 Typed abstentions carry every missing thing (depends T004, T008)
- [ ] T010 [US1] MEDULLA-CQ-RESEARCH-R007 Acceptance on a recorded research corpus (depends T008, T009)
- [ ] T011 [US4] MEDULLA-CQ-RESEARCH-R008 The machine-checked question projects ProvenClaims (depends T008)
- [ ] T012 [US1] MEDULLA-CQ-RESEARCH-R009 Hot-path proof for the research questions (depends T010, T011)
- [ ] T013 [US1] MEDULLA-CQ-RESEARCH-R010 The served door through Arbora (depends T008)
- [ ] T014 [US1] MEDULLA-CQ-RESEARCH-R001 Register the spec in specs/README.md and run the public-spec gate
- [ ] T015 [US2] MEDULLA-CQ-RESEARCH-R011 Status gates entry, promotion and reporting (depends T002, T005, T010)
- [ ] T016 [US1] MEDULLA-CQ-RESEARCH-R012 Add the general research request kind to the served door. Bound to tests/research_competency/test_competency_served.py::test_a_general_request_runs_the_loop.
- [ ] T016 [US1] MEDULLA-CQ-RESEARCH-R013 Serve showcase question UC-Q6 (paper result and code agreement) with its checks and gated actions (depends T008)
