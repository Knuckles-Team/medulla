# MEDULLA-LEAN-JUSTIFICATION tasks

Ordered implementation and verification. Each task names its row(s). [P] marks
tasks that can proceed in parallel.

## Phase 1 — backend port and dispatch

- [ ] T001 [P] [US1] `MEDULLA-LEAN-JUSTIFICATION-R001`: create crate
      `crates/medulla-prover` with `src/port.rs` (`ProverBackend`,
      `ProofCheck`, `ProverRefusal`, single-adapter registry). Bound test:
      `port.rs::tests::exactly_one_backend_registers`.
- [ ] T002 [P] [US1] `MEDULLA-LEAN-JUSTIFICATION-R001`: implement
      `src/lean_adapter.rs` (elan toolchain, pinned digest, batched kernel
      invocation, `PROVER_UNAVAILABLE` on missing/mismatched toolchain).
      Bound test: `lean_adapter.rs::tests::missing_toolchain_refuses_unavailable`.
- [ ] T003 [US2] `MEDULLA-LEAN-JUSTIFICATION-R002`: implement
      `src/dispatch.rs` (pure decidability dispatch; testimony/empirical/
      unformalized → `CLAIM_NOT_DECIDABLE`, evidence class unchanged). Bound
      test: `dispatch.rs::tests::testimony_and_measurement_claims_refuse_not_decidable`.
- [ ] T004 [P] [US2] `MEDULLA-LEAN-JUSTIFICATION-R002`, `-R004`: register
      error codes (`CLAIM_NOT_DECIDABLE`, `PROVER_BUDGET_EXCEEDED`,
      `PROVER_UNAVAILABLE`, `PROOF_DIGEST_MISMATCH`) in
      `crates/medulla-capabilities/src/error_routing.rs`; add knob
      `reasoning.prover_max_steps` in `scheduler_config.rs`.

## Phase 2 — proof binding and served surfaces

- [ ] T005 [US1] `MEDULLA-LEAN-JUSTIFICATION-R003`: bind checked proofs as
      R006 `Proof{premises, generation, rule_digests}`; add the `PROVEN`
      evidence-class variant in `crates/medulla-epistemic/src/evidence.rs`
      (no parallel type).
- [ ] T006 [US1] `MEDULLA-LEAN-JUSTIFICATION-R003`: serve `Method::JustifyClaim`
      (new arm beside the R608 methods, recipe of R650.3) and confirm
      `WITH PROOF` + `EpistemicStatus` return the bound proof unchanged;
      stale generation refuses `PROOF_GENERATION_STALE`. Bound test:
      `tests/reasoning/test_lean_justification_served.py::test_proven_claim_round_trips_through_with_proof_and_epistemic_status` (L4).
- [ ] T007 [US2] `MEDULLA-LEAN-JUSTIFICATION-R004`: meter backend work through
      the existing `StepMeter` family (no second counter); exhaustion →
      `PROVER_BUDGET_EXCEEDED` + partial proof; crash/timeout →
      `PROVER_UNAVAILABLE`; prior state served unchanged. Bound test:
      `dispatch.rs::tests::exhausted_budget_returns_partial_proof`.

## Phase 3 — pack import and verdict mapping

- [ ] T008 [US1] `MEDULLA-LEAN-JUSTIFICATION-R005`: proof-payload individuals
      in `ConnectorPack.Import`; digest verification at import through the
      R001 backend; mismatch refuses the payload. Bound test:
      `tests/packs/test_proof_payload_import.py::test_digest_mismatch_refuses_payload`.
- [ ] T009 [US3] `MEDULLA-LEAN-JUSTIFICATION-R006`: total, additive
      verdict-to-evidence-class mapping in `evidence.rs`; contradiction →
      evidence + proposal only (R034 authority), never automatic retraction.
      Bound test: `evidence.rs::tests::verdict_mapping_is_total_and_additive`.

## Verification

- [ ] T010 [US1-US3] Run the repo gates (build, clippy, tests, no-duplicate-
      authority check: one prover port, one adapter, one proof shape, one
      budget counter family, one retraction authority). Confirm SC-001..SC-003.
- [ ] T011 Open the landing PR with a `Spec: MEDULLA-LEAN-JUSTIFICATION-R001`
      (and per-row) trailer and the bound tests above.
