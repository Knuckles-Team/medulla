# MEDULLA-LEAN-JUSTIFICATION — Implementation tasks

Governing spec: [spec.md](spec.md). Design: [plan.md](plan.md). Rows: [requirements.md](requirements.md).

Each task line reads `- [ ] T001 [P] [US1] <ID>-R012.4 description`. The task number and the row ID are required. `[P]` marks a task that may run in parallel. `[US1]` names the user story. Order tasks producer first.

## Phase 1 — one predicate and the receipt contract

- [ ] T001 [P] [US2] MEDULLA-LEAN-JUSTIFICATION-R009 add `ProofReceipt::is_passing`, `ProofReceipt::is_proven` and `PROOF_STANDARD_AXIOMS` to `crates/medulla-types/src/proof.rs`; make `receipt_standing`, `proof_standing`, `proven_rows` and `bind_proof` call them and delete their own comparisons. Bound tests: `proof.rs::tests::is_proven_needs_pass_no_sorry_bindings_and_standard_axioms`, `port.rs::tests::a_receipt_on_a_user_axiom_binds_no_proof`.
- [ ] T002 [P] [US1] MEDULLA-LEAN-JUSTIFICATION-R007 keep the checker-vocabulary pin in `ProofReceipt::check`. Bound test: `proof.rs::tests::receipt_check_pins_the_checker_vocabulary`.
- [ ] T003 [US1] MEDULLA-LEAN-JUSTIFICATION-R012 add `statement_digest`, `type_digest`, `toolchain_digest` and `checker_run_id` to `ProofReceipt` (`serde(default)`); add `ToolchainPin` and `admit_receipt` to `crates/medulla-prover/src/job.rs`; add the five refusal codes to `ServerErrorCode` and the `PROOF_` families. Bound test: `job.rs::tests::each_receipt_binding_refuses_with_its_code`.

## Phase 2 — the job path

- [ ] T005 [US1] MEDULLA-LEAN-JUSTIFICATION-R007 re-anchor `ProofReceipt`/`ProofVerdict` at `crates/medulla-types/src/proof.rs` with the re-export from `crates/medulla-decision-statistical-types/src/claims.rs`; add the checker-vocabulary pin (`PROOF_CHECKER_IDS = {"lean4"}`) to `ProofReceipt::check`. Bound test: `claims.rs::tests::proof_receipt_round_trips_and_refuses_invalid` extended with the `lean4-kernel` drift case (L1).
- [ ] T006 [US1] MEDULLA-LEAN-JUSTIFICATION-R003 reshape `JustifyClaimResult` to `{claim_id, receipt, proof: Option<Proof>}`; bind `proof` only from a passing, sorry-free receipt (premises = theorem-statement digest + toolchain-version string); update the generated contract models in one series; confirm `WITH PROOF` and the claim-state standing surfaces return the bound proof unchanged; a stale generation refuses `PROOF_GENERATION_STALE`. Bound test: `tests/reasoning/test_lean_justification_served.py::test_proven_claim_round_trips_through_with_proof_and_epistemic_status` (L4) against a stub door — the connector's receipt, no fabricated axioms; a sorry receipt records as-is, standing `unproven`.
- [ ] T007 [US2] MEDULLA-LEAN-JUSTIFICATION-R004 keep the metering through the existing `StepMeter` family (no second counter); exhaustion refuses `PROVER_BUDGET_EXCEEDED` and the served method returns no partial proof; `CHECK_TIMEOUT`, an absent door and a crash return `PROVER_UNAVAILABLE`; prior state served unchanged. Bound test: `dispatch.rs::tests::exhausted_budget_returns_partial_proof`.
- [ ] T004 [US1] MEDULLA-LEAN-JUSTIFICATION-R001 add `JobKind::ProofCheck` and `HeavyCapability::ProofCheck`; add `proof_check_job` to `crates/medulla-prover/src/job.rs`; refuse the kind on served `Submit` and in the in-engine executor; delete `lean_adapter.rs`, the `ProverBackend` port, `ProverRegistry`, `production_backend`, `LEAN_DOOR_URL_ENV` and the `ureq` dependency. Bound tests: `job.rs::tests::a_theorem_becomes_one_proof_check_job`, `job.rs::tests::an_absent_or_malformed_pin_refuses_unavailable`, `proof_check.rs::tests::served_submit_refuses_a_proof_check_job`.
- [ ] T005 [US2] MEDULLA-LEAN-JUSTIFICATION-R002 keep `src/dispatch.rs` pure; it admits a theorem for a job instead of calling a backend. Bound test: `dispatch.rs::tests::testimony_and_measurement_claims_refuse_not_decidable`.
- [ ] T006 [US2] MEDULLA-LEAN-JUSTIFICATION-R004 meter one step per enqueue through the `StepMeter` family; exhaustion enqueues nothing. Bound test: `dispatch.rs::tests::exhausted_budget_returns_partial_proof`.
- [ ] T007 [US1] MEDULLA-LEAN-JUSTIFICATION-R003 move the `JustifyClaim` arm to the jobs router arm and `medulla_h_jobs::jobs::proof_check::handle_justify_claim`; reshape `JustifyClaimResult` to `{claim_id, job_id, statement_digest}` and regenerate the contract models in one series. Bound test: `proof_check.rs::tests::justify_claim_enqueues_and_returns_the_job_reference`.
- [ ] T008 [US1] MEDULLA-LEAN-JUSTIFICATION-R012 add `JobOp::WorkerProofReceipt` and `proof_check::handle_worker_proof_receipt` (admission through `registered_host_declaration`, lease fencing, `admit_receipt`, stage and publish with the bound proof). Bound test: `proof_check.rs::tests::a_receipt_from_an_unadmitted_caller_refuses`.
- [ ] T009 [US1] MEDULLA-LEAN-JUSTIFICATION-R010 declare `JustifyClaim` `mutates: true`, `JobsRedb`, `audited: true` with its audit line; append one operation-audit record per answered request and receipt. Bound test: `proof_check.rs::tests::requests_and_receipts_are_audited`.

## Phase 3 — pack import, landing and verdict mapping

- [ ] T010 [US1] MEDULLA-LEAN-JUSTIFICATION-R005 verify both claimed digests at import against the statement and the engine pin; enqueue one job per verified payload and warn `PROOF_CHECK_PENDING`. Bound tests: `proof_payload.rs::tests::a_mismatched_digest_refuses_and_a_verified_payload_is_admitted`, `tests/packs/test_proof_payload_import.py::test_digest_mismatch_refuses_payload`.
- [ ] T011 [US1] MEDULLA-LEAN-JUSTIFICATION-R003 land the receipt by `RecordEvidence{proof_job}` (MEDULLA-DECISION-ENGINE-R652.10). Bound test: `tests/reasoning/test_lean_justification_served.py::test_proven_claim_round_trips_through_with_proof_and_epistemic_status`.
- [ ] T012 [US3] MEDULLA-LEAN-JUSTIFICATION-R006 keep the total, additive verdict-to-evidence-class mapping. Bound test: `evidence.rs::tests::verdict_mapping_is_total_and_additive`.

## Verification

- [ ] T010 [US1] MEDULLA-LEAN-JUSTIFICATION-R007 run the repo gates (build, clippy, tests, no-duplicate-authority check: one prover port, one client adapter, one receipt type, one proof shape, one budget counter family, one retraction authority, and the engine spawns no `lean` or `lake` process). Confirm SC-001 through SC-004.
- [ ] T011 [US1] MEDULLA-LEAN-JUSTIFICATION-R003 open the landing PR with a `Spec:` trailer citing the delivered rows and the bound tests above.
- [ ] T012 [US1] MEDULLA-LEAN-JUSTIFICATION-R008.1 model the subsystem in the planned model file, prove `lj/proves_edge_binds_content_hash` under the pinned toolchain, and wire the bound test. Bound test: `tests/formal/test_proves_edge.py::test_stale_edge_never_reports_proven` (planned).
- [ ] T013 [US1] MEDULLA-LEAN-JUSTIFICATION-R008.2 model the subsystem in the planned model file, prove `lj/answers_carry_current_proofs` under the pinned toolchain, and wire the bound test. Bound test: `tests/formal/test_proof_carrying_answers.py::test_standing_reads_proven_only_while_current` (planned).
- [ ] T013 [US1] MEDULLA-LEAN-JUSTIFICATION-R007 run the repo gates; confirm the engine opens no outbound connection for a check, one receipt type, one predicate, one proof shape, one budget counter family and one retraction authority. Confirm SC-001 through SC-004.

## Network claims

- [ ] T014 [US1] MEDULLA-LEAN-JUSTIFICATION-R011 Network claims keep their level (rollup)
- [ ] T015 [US1] MEDULLA-LEAN-JUSTIFICATION-R011.1 The network check result type carries a level per claim
- [ ] T016 [US1] MEDULLA-LEAN-JUSTIFICATION-R011.2 Each claim lands as evidence. The level is kept

## Toolchain set

- [ ] T017 [US1] MEDULLA-LEAN-JUSTIFICATION-R011.3 The engine accepts a set of toolchains and requires one for new proofs
