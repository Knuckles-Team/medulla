# MEDULLA-LEAN-JUSTIFICATION — Implementation tasks

Governing spec: [spec.md](spec.md). Design: [plan.md](plan.md). Rows: [requirements.md](requirements.md).

Each task line reads `- [ ] T001 [P] [US1] <ID>-R012.4 description`. The task number and the row ID are required. `[P]` marks a task that may run in parallel. `[US1]` names the user story. Order tasks producer first.

## Phase 1 — one predicate and the receipt contract

- [ ] T001 [P] [US2] MEDULLA-LEAN-JUSTIFICATION-R009 add `ProofReceipt::is_passing`, `ProofReceipt::is_proven` and `PROOF_STANDARD_AXIOMS` to `crates/medulla-types/src/proof.rs`; make `receipt_standing`, `proof_standing`, `proven_rows` and `bind_proof` call them and delete their own comparisons. Bound tests: `proof.rs::tests::is_proven_needs_pass_no_sorry_bindings_and_standard_axioms`, `port.rs::tests::a_receipt_on_a_user_axiom_binds_no_proof`.
- [ ] T002 [P] [US1] MEDULLA-LEAN-JUSTIFICATION-R007 keep the checker-vocabulary pin in `ProofReceipt::check`. Bound test: `proof.rs::tests::receipt_check_pins_the_checker_vocabulary`.
- [ ] T003 [US1] MEDULLA-LEAN-JUSTIFICATION-R008 add `statement_digest`, `type_digest`, `toolchain_digest` and `checker_run_id` to `ProofReceipt` (`serde(default)`); add `ToolchainPin` and `admit_receipt` to `crates/medulla-prover/src/job.rs`; add the five refusal codes to `ServerErrorCode` and the `PROOF_` families. Bound test: `job.rs::tests::each_receipt_binding_refuses_with_its_code`.

## Phase 2 — the job path

- [ ] T004 [US1] MEDULLA-LEAN-JUSTIFICATION-R001 add `JobKind::ProofCheck` and `HeavyCapability::ProofCheck`; add `proof_check_job` to `crates/medulla-prover/src/job.rs`; refuse the kind on served `Submit` and in the in-engine executor; delete `lean_adapter.rs`, the `ProverBackend` port, `ProverRegistry`, `production_backend`, `LEAN_DOOR_URL_ENV` and the `ureq` dependency. Bound tests: `job.rs::tests::a_theorem_becomes_one_proof_check_job`, `job.rs::tests::an_absent_or_malformed_pin_refuses_unavailable`, `proof_check.rs::tests::served_submit_refuses_a_proof_check_job`.
- [ ] T005 [US2] MEDULLA-LEAN-JUSTIFICATION-R002 keep `src/dispatch.rs` pure; it admits a theorem for a job instead of calling a backend. Bound test: `dispatch.rs::tests::testimony_and_measurement_claims_refuse_not_decidable`.
- [ ] T006 [US2] MEDULLA-LEAN-JUSTIFICATION-R004 meter one step per enqueue through the `StepMeter` family; exhaustion enqueues nothing. Bound test: `dispatch.rs::tests::exhausted_budget_returns_partial_proof`.
- [ ] T007 [US1] MEDULLA-LEAN-JUSTIFICATION-R003 move the `JustifyClaim` arm to the jobs router arm and `medulla_h_jobs::jobs::proof_check::handle_justify_claim`; reshape `JustifyClaimResult` to `{claim_id, job_id, statement_digest}` and regenerate the contract models in one series. Bound test: `proof_check.rs::tests::justify_claim_enqueues_and_returns_the_job_reference`.
- [ ] T008 [US1] MEDULLA-LEAN-JUSTIFICATION-R008 add `JobOp::WorkerProofReceipt` and `proof_check::handle_worker_proof_receipt` (admission through `registered_host_declaration`, lease fencing, `admit_receipt`, stage and publish with the bound proof). Bound test: `proof_check.rs::tests::a_receipt_from_an_unadmitted_caller_refuses`.
- [ ] T009 [US1] MEDULLA-LEAN-JUSTIFICATION-R010 declare `JustifyClaim` `mutates: true`, `JobsRedb`, `audited: true` with its audit line; append one operation-audit record per answered request and receipt. Bound test: `proof_check.rs::tests::requests_and_receipts_are_audited`.

## Phase 3 — pack import, landing and verdict mapping

- [ ] T010 [US1] MEDULLA-LEAN-JUSTIFICATION-R005 verify both claimed digests at import against the statement and the engine pin; enqueue one job per verified payload and warn `PROOF_CHECK_PENDING`. Bound tests: `proof_payload.rs::tests::a_mismatched_digest_refuses_and_a_verified_payload_is_admitted`, `tests/packs/test_proof_payload_import.py::test_digest_mismatch_refuses_payload`.
- [ ] T011 [US1] MEDULLA-LEAN-JUSTIFICATION-R003 land the receipt by `RecordEvidence{proof_job}` (MEDULLA-DECISION-ENGINE-R652.10). Bound test: `tests/reasoning/test_lean_justification_served.py::test_proven_claim_round_trips_through_with_proof_and_epistemic_status`.
- [ ] T012 [US3] MEDULLA-LEAN-JUSTIFICATION-R006 keep the total, additive verdict-to-evidence-class mapping. Bound test: `evidence.rs::tests::verdict_mapping_is_total_and_additive`.

## Verification

- [ ] T013 [US1] MEDULLA-LEAN-JUSTIFICATION-R007 run the repo gates; confirm the engine opens no outbound connection for a check, one receipt type, one predicate, one proof shape, one budget counter family and one retraction authority. Confirm SC-001 through SC-004.
