# MEDULLA-LEAN-JUSTIFICATION — Implementation tasks

Governing spec: [spec.md](spec.md). Design: [plan.md](plan.md). Rows: [requirements.md](requirements.md).

Each task line reads `- [ ] T001 [P] [US1] <ID>-R012.4 description`. The task number and the row ID are required. `[P]` marks a task that may run in parallel. `[US1]` names the user story. Order tasks producer first.

## Phase 1 — client adapter and transport seam

- [ ] T001 [P] [US1] MEDULLA-LEAN-JUSTIFICATION-R001 keep the crate `crates/medulla-prover` with `src/port.rs` (`ProverBackend`, `ProofCheck`, `ProverRefusal`, single-adapter registry) and reshape `CheckRequest` to carry the connector workspace's check target (project directory, file, declaration). Bound test: `port.rs::tests::exactly_one_backend_registers`.
- [ ] T002 [US1] MEDULLA-LEAN-JUSTIFICATION-R001 reshape `src/lean_adapter.rs` into the lean-mcp client adapter: a `LeanCheckTransport` port with the production door transport (JSON POST to `MEDULLA_LEAN_DOOR_URL`, receipt read-back) and a fake transport for unit tests; remove every elan/toolchain spawn path; enforce the pin (`MEDULLA_LEAN_TOOLCHAIN_PIN` against the receipt's trimmed `toolchain_version`) and the R001/R007 refusal mapping. Bound test: `lean_adapter.rs::tests::missing_toolchain_refuses_unavailable`.
- [ ] T003 [US2] MEDULLA-LEAN-JUSTIFICATION-R002 keep `src/dispatch.rs` (pure decidability dispatch; testimony/empirical/unformalized content refuses `CLAIM_NOT_DECIDABLE`, evidence class unchanged); the admitted theorem content carries the check target. Bound test: `dispatch.rs::tests::testimony_and_measurement_claims_refuse_not_decidable`.
- [ ] T004 [P] [US2] MEDULLA-LEAN-JUSTIFICATION-R002 keep the error codes (`CLAIM_NOT_DECIDABLE`, `PROVER_BUDGET_EXCEEDED`, `PROVER_UNAVAILABLE`, `PROOF_DIGEST_MISMATCH`) in `crates/medulla-capabilities/src/error_routing.rs`; keep the knob `reasoning.prover_max_steps` in `crates/medulla-work-types/src/scheduler_config.rs`.

## Phase 2 — the receipt seam and served surfaces

- [ ] T005 [US1] MEDULLA-LEAN-JUSTIFICATION-R007 re-anchor `ProofReceipt`/`ProofVerdict` at `crates/medulla-types/src/proof.rs` with the re-export from `crates/medulla-decision-statistical-types/src/claims.rs`; add the checker-vocabulary pin (`PROOF_CHECKER_IDS = {"lean4"}`) to `ProofReceipt::check`. Bound test: `claims.rs::tests::proof_receipt_round_trips_and_refuses_invalid` extended with the `lean4-kernel` drift case (L1).
- [ ] T006 [US1] MEDULLA-LEAN-JUSTIFICATION-R003 reshape `JustifyClaimResult` to `{claim_id, receipt, proof: Option<Proof>}`; bind `proof` only from a passing, sorry-free receipt (premises = theorem-statement digest + toolchain-version string); update the generated contract models in one series; confirm `WITH PROOF` and the claim-state standing surfaces return the bound proof unchanged; a stale generation refuses `PROOF_GENERATION_STALE`. Bound test: `tests/reasoning/test_lean_justification_served.py::test_proven_claim_round_trips_through_with_proof_and_epistemic_status` (L4) against a stub door — the connector's receipt, no fabricated axioms; a sorry receipt records as-is, standing `unproven`.
- [ ] T007 [US2] MEDULLA-LEAN-JUSTIFICATION-R004 keep the metering through the existing `StepMeter` family (no second counter); exhaustion refuses `PROVER_BUDGET_EXCEEDED` and the served method returns no partial proof; `CHECK_TIMEOUT`, an absent door and a crash return `PROVER_UNAVAILABLE`; prior state served unchanged. Bound test: `dispatch.rs::tests::exhausted_budget_returns_partial_proof`.

## Phase 3 — pack import and verdict mapping

- [ ] T008 [US1] MEDULLA-LEAN-JUSTIFICATION-R005 proof-payload individuals in `ConnectorPack.Import` carry the connector check target (`projectDir`, `file`, `declaration` beside the existing properties); digest verification at import runs through the R001 connector adapter — the claimed toolchain digest against the SHA-256 of the receipt's trimmed toolchain-version string; a mismatch refuses the payload; a non-passing receipt is never recorded. Bound test: `tests/packs/test_proof_payload_import.py::test_digest_mismatch_refuses_payload`.
- [ ] T009 [US3] MEDULLA-LEAN-JUSTIFICATION-R006 keep the total, additive verdict-to-evidence-class mapping in `crates/medulla-epistemic/src/evidence.rs`; contradiction enters as evidence plus a proposal only (`MEDULLA-DECISION-ENGINE-R034` authority), never automatic retraction. Bound test: `evidence.rs::tests::verdict_mapping_is_total_and_additive`.

## Verification

- [ ] T010 [US1] MEDULLA-LEAN-JUSTIFICATION-R007 run the repo gates (build, clippy, tests, no-duplicate-authority check: one prover port, one client adapter, one receipt type, one proof shape, one budget counter family, one retraction authority, and the engine spawns no `lean` or `lake` process). Confirm SC-001 through SC-004.
- [ ] T011 [US1] MEDULLA-LEAN-JUSTIFICATION-R003 open the landing PR with a `Spec:` trailer citing the delivered rows and the bound tests above.
- [ ] T012 [US1] MEDULLA-LEAN-JUSTIFICATION-R008.1 model the subsystem in the planned model file, prove `lj/proves_edge_binds_content_hash` under the pinned toolchain, and wire the bound test. Bound test: `tests/formal/test_proves_edge.py::test_stale_edge_never_reports_proven` (planned).
- [ ] T013 [US1] MEDULLA-LEAN-JUSTIFICATION-R008.2 model the subsystem in the planned model file, prove `lj/answers_carry_current_proofs` under the pinned toolchain, and wire the bound test. Bound test: `tests/formal/test_proof_carrying_answers.py::test_standing_reads_proven_only_while_current` (planned).

## Network claims

- [ ] T014 [US1] MEDULLA-LEAN-JUSTIFICATION-R009 Network claims keep their level (rollup)
- [ ] T015 [US1] MEDULLA-LEAN-JUSTIFICATION-R009.1 The network check result type carries a level per claim
- [ ] T016 [US1] MEDULLA-LEAN-JUSTIFICATION-R009.2 Each claim lands as evidence. The level is kept

## Toolchain set

- [ ] T017 [US1] MEDULLA-LEAN-JUSTIFICATION-R009.3 The engine accepts a set of toolchains and requires one for new proofs
