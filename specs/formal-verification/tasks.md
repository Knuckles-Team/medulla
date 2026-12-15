# MEDULLA-FORMAL-VERIFICATION — Implementation tasks

Governing spec: [spec.md](spec.md). Design: [plan.md](plan.md). Rows: [requirements.md](requirements.md).

Tasks follow the implementation order, producer first: the pin and the registry (the producers), then the gate, the oracle and the discipline checks, the trace validation, the repair loop, the generator, and the capability-family models last.

## Phase 1 — toolchain pin and proof registry (producers)

- [ ] T001 [P] [US1] MEDULLA-FORMAL-VERIFICATION-R001.1 add `formal/toolchain.toml` (planned) with the release pin and the library cache digest; the check runner (planned, `crates/medulla-prover/src/proof_check.rs`) verifies the digest before any build and refuses `FORMAL_TOOLCHAIN_MISMATCH` / `FORMAL_TOOLCHAIN_MISSING`. Bound test: `tests/formal/test_toolchain_pin.py::test_verdict_depends_on_the_pin_alone` (planned).
- [ ] T002 [US1] MEDULLA-FORMAL-VERIFICATION-R001.3 add the proof registry (planned, `crates/medulla-prover/src/proof_registry.rs`): one table of model path, content hash, toolchain digest and verdict; staleness is one pure function of the recorded and current hash; a stale proof reads stale and never verified. Bound test: `tests/formal/test_proof_registry.py::test_stale_proof_reports_stale` (planned).

## Phase 2 — touched-proof gate

- [ ] T003 [US1] MEDULLA-FORMAL-VERIFICATION-R001.2 add the touch-set computation (planned, `scripts/check_touched_proofs.py`) and the `formal-proofs` CI job (planned, `.github/workflows/ci.yml`): re-check exactly the touched models, fail `FORMAL_CHECK_FAILED` on a failed touched proof, and record the empty touch set for a proof-free change. Bound test: `tests/formal/test_touched_gate.py::test_touch_set_equals_changed_content` (planned).

## Phase 3 — oracle, float discipline, trace validation

- [ ] T004 [P] [US2] MEDULLA-FORMAL-VERIFICATION-R001.5 add the oracle harness (planned, `crates/medulla-prover/src/oracle.rs`) running the compiled reference as a child process; property tests compare engine and model answers on generated inputs within the declared bound. Bound test: `tests/formal/test_oracle_equivalence.py::test_engine_matches_reference_on_generated_inputs` (planned).
- [ ] T005 [US2] MEDULLA-FORMAL-VERIFICATION-R001.6 add the discipline scan (planned, `scripts/check_float_bounds.py`) over theorem statements and bound declarations; every float kernel carries a declared bound and no exactness claim for float code. Bound test: `tests/formal/test_float_bounds.py::test_float_results_within_declared_bounds` (planned).
- [ ] T006 [P] [US1] MEDULLA-FORMAL-VERIFICATION-R001.4 add the trace validator (planned, `crates/medulla-prover/src/trace_validate.rs`) replaying recorded traces against the compiled reference model; a model-rejected trace fails the run. Bound test: `tests/formal/test_trace_validation.py::test_recorded_trace_validates` (planned).

## Phase 4 — repair loop and statechart generator

- [ ] T007 [US3] MEDULLA-FORMAL-VERIFICATION-R001.7 add the repair loop (planned, `crates/medulla-prover/src/proof_repair.rs`) through the `ProverBackend` port, metered by the MEDULLA-LEAN-JUSTIFICATION-R004 budget family: bounded attempts, one recorded outcome per attempt, `FORMAL_REPAIR_EXHAUSTED` on exhaustion. Bound test: `tests/formal/test_proof_repair.py::test_repair_terminates_with_outcomes` (planned).
- [x] T008 [US1] MEDULLA-FORMAL-VERIFICATION-R001.8 add the statechart generator (`scripts/export_statecharts.py`) over the definition-time-checked machines declared under `crates/*/src`: the emitted model equals the transition function on every sampled pair and carries the three invariants. Bound test: `tests/formal/test_statechart_export.py::test_exported_models_carry_the_three_invariants` (+ companion tests in the same file; Rust-side binding `crates/medulla-store/tests/formal_model_binding.rs` and `crates/medulla-h-jobs/tests/formal_model_binding.rs`, cargo, run wherever cargo is available).

## Phase 5 — capability-family models

- [ ] T009 [P] [US1] MEDULLA-FORMAL-VERIFICATION-R001.9 add the quantum model (planned, `formal/models/quantum.lean`): gate unitarity, matrix semantics and stabilizer correctness; the three theorems check against the current content. Bound test: `tests/formal/test_quantum_model.py::test_gate_unitarity_and_simulator_semantics` (planned).
- [ ] T010 [P] [US1] MEDULLA-FORMAL-VERIFICATION-R001.10 add the geometry model (planned, `formal/models/geometry.lean`): determinism and the stated error bounds under the stated assumptions. Bound test: `tests/formal/test_geometry_model.py::test_geometry_theorems_under_assumptions` (planned).
- [ ] T011 [US1] MEDULLA-FORMAL-VERIFICATION-R001.11 add the aggregate-merge model (planned, `formal/models/time_series.lean`): the merged result equals the single pass within the declared bound; the oracle measures the merge kernel against the model over seeded series. Bound test: `tests/formal/test_aggregate_merge.py::test_merge_equals_single_pass` (planned).

## Verification

- [ ] T012 [US1] MEDULLA-FORMAL-VERIFICATION-R001 run the repo gates and the spec gate; confirm SC-001 through SC-004; open the landing PR with a `Spec:` trailer citing the delivered rows and the bound tests above.
