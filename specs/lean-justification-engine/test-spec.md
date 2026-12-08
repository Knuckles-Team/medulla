# MEDULLA-LEAN-JUSTIFICATION — Test specification

Governing spec: [spec.md](spec.md).

Test contract for the rows of `MEDULLA-LEAN-JUSTIFICATION`. Positive, negative, integration, and quality proof. Each test names its row and the acceptance scenario it proves.

## Positive

- **T-001** (`MEDULLA-LEAN-JUSTIFICATION-R001`): a known decidable claim (finite integer arithmetic) checks through the lean-mcp client adapter — a fake transport in unit tests, a stub HTTP door in the served tests — and returns the receipt-bound `ProofCheck` with the theorem digest and the connector's receipt bound (`crates/medulla-prover/src/port.rs::tests::exactly_one_backend_registers`, `crates/medulla-prover/src/lean_adapter.rs::tests::missing_toolchain_refuses_unavailable`, (planned)). Proves US1 scenario 1.
- **T-002** (`MEDULLA-LEAN-JUSTIFICATION-R002`, `MEDULLA-LEAN-JUSTIFICATION-R003`): a decidable claim justified through `Method::JustifyClaim` returns the connector's receipt and the derived R006 proof; read `WITH PROOF`, the proof's premises and generation match the recorded proof; the claim-state standing surface reports `proven` (`tests/reasoning/test_lean_justification_served.py::test_proven_claim_round_trips_through_with_proof_and_epistemic_status` (planned) (L4)). Proves US1 scenarios 1–2.
- **T-003** (`MEDULLA-LEAN-JUSTIFICATION-R005`): a pack with one valid proof payload imports; the valid justification is recorded and served (`tests/packs/test_proof_payload_import.py::test_digest_mismatch_refuses_payload` (planned)). Proves US1 scenario 1 (import path).

## Negative

- **T-004** (`MEDULLA-LEAN-JUSTIFICATION-R001`): registering a second `ProverBackend` adapter is a build-time refusal (`crates/medulla-prover/src/port.rs::tests::a_second_adapter_registration_is_refused`, (planned)). Proves edge case "two backends are never registered".
- **T-005** (`MEDULLA-LEAN-JUSTIFICATION-R002`): a testimony record and an empirical measurement claim both refuse `CLAIM_NOT_DECIDABLE`; their evidence classes are unchanged (`crates/medulla-prover/src/dispatch.rs::tests::testimony_and_measurement_claims_refuse_not_decidable`, (planned)). Proves US2 scenario 1.
- **T-006** (`MEDULLA-LEAN-JUSTIFICATION-R004`): exhausting `reasoning.prover_max_steps` returns `PROVER_BUDGET_EXCEEDED` with a partial proof (statement digest, no receipt), never a silent full proof; the claim's evidence class is unchanged (`crates/medulla-prover/src/dispatch.rs::tests::exhausted_budget_returns_partial_proof`, (planned)). Proves US2 scenario 2.
- **T-007** (`MEDULLA-LEAN-JUSTIFICATION-R001`): an absent door endpoint or toolchain pin, an unreachable door, a connector toolchain refusal (`TOOLCHAIN_MISMATCH`, `TOOLCHAIN_MISSING`), a `CHECK_TIMEOUT`, or a receipt whose toolchain version does not verify against the pin all refuse `PROVER_UNAVAILABLE`; prior justification state is served unchanged and no door call is made when the pin or endpoint is absent (`crates/medulla-prover/src/lean_adapter.rs::tests::missing_toolchain_refuses_unavailable`, (planned)). Proves US3 scenario 2.
- **T-008** (`MEDULLA-LEAN-JUSTIFICATION-R003`, `MEDULLA-LEAN-JUSTIFICATION-R005`, `MEDULLA-LEAN-JUSTIFICATION-R007`): a digest-mismatched proof payload is refused at import with `PROOF_DIGEST_MISMATCH`; no served surface reports it proven. A `sorry`-marked proof is NOT a digest mismatch: it travels as its receipt (`verdict: fail`, `has_sorry: true`), records as-is, and the standing reads `unproven` (`tests/packs/test_proof_payload_import.py::test_digest_mismatch_refuses_payload`, (planned)). Proves edge case "sorry-marked proof" and US2 scenario 3.
- **T-009** (`MEDULLA-LEAN-JUSTIFICATION-R003`): a stale-generation read refuses `PROOF_GENERATION_STALE` and does not silently drop the claim to unproven (`tests/reasoning/test_lean_justification_served.py::test_proven_claim_round_trips_through_with_proof_and_epistemic_status`, (planned) (L4)). Proves edge case "stale generation".
- **T-012** (`MEDULLA-LEAN-JUSTIFICATION-R007`): a receipt whose `checker_id` is outside the pinned vocabulary (`lean4-kernel`) refuses `PROOF_RECEIPT_INVALID` at the evidence write; `lean4` passes the pin (`crates/medulla-decision-statistical-types/src/claims.rs::tests::proof_receipt_round_trips_and_refuses_invalid` (planned)). Proves edge case "checker vocabulary".
- **T-013** (`MEDULLA-LEAN-JUSTIFICATION-R001`): the connector's tool-level refusals (`FILE_NOT_FOUND`, `PATH_OUTSIDE_WORKSPACE`, `DECLARATION_INVALID`, ...) pass through to the caller as the connector's own typed errors — never prover refusal codes and never results (adapter unit tests through the fake transport, (planned)). Proves US2 scenario 4.

## Integration

- **T-010** (`MEDULLA-LEAN-JUSTIFICATION-R001`–`MEDULLA-LEAN-JUSTIFICATION-R007`, L4 journey): import a research pack whose claims mix decidable arithmetic, testimony, and empirical measurements; justify; read `WITH PROOF` and the claim-state standing surfaces; assert the decidable claims are `PROVEN` through their landed receipts, the testimony/empirical claims keep their classes, and tenant isolation holds across two tenants. Proves US1 scenarios 1–3 and US2 scenario 1 end to end.
- **T-011** (`MEDULLA-LEAN-JUSTIFICATION-R006`, `MEDULLA-DECISION-ENGINE-R034`): a `PROVEN` result contradicting a stored belief records the proof as evidence and yields a retraction proposal only; no automatic retraction without the separate authorization step (`crates/medulla-epistemic/src/evidence.rs::tests::verdict_mapping_is_total_and_additive`). Proves US3 scenario 1.
- **T-014** (`MEDULLA-LEAN-JUSTIFICATION-R007`, L4): the served justification journey consumes the connector-produced receipt end to end against a stub door — the receipt is the connector's (`checker_id` `lean4`, the connector's real axioms), no test-fabricated axiom fixture exists, and a failing receipt from the same door records with the standing reading `unproven` (`tests/reasoning/test_lean_justification_served.py::test_proven_claim_round_trips_through_with_proof_and_epistemic_status` (planned)). Proves SC-004.

## Quality and release proof

- **Q-001** (`SC-002`): no-duplicate-authority check — one prover port, one client adapter, one receipt type (one anchor, no mirror), one proof shape (`MEDULLA-FEDERATED-QUERY-R006`), one budget counter family (`MEDULLA-FEDERATED-QUERY-R001`/`R003`), one retraction authority (`MEDULLA-DECISION-ENGINE-R034`), and the engine spawns no `lean` or `lake` process.
- **Q-002** (`SC-001`): the three bound tests (T-002, T-005, T-006) pass.
- **Q-003** (`SC-003`): T-008 passes — no mismatched proof is ever served proven, and no sorry receipt is ever refused with `PROOF_DIGEST_MISMATCH`.
- **Q-004**: repo gates green (`cargo clippy --workspace --all-targets -- -D warnings`, `cargo fmt --check`, the test suite, `scripts/check_generated_parity.py`, `scripts/check_public_specs.py`); no private document or local workspace path is required to build or verify.

## Coverage map

| Row | Positive | Negative | Integration | Quality |
|---|---|---|---|---|
| `MEDULLA-LEAN-JUSTIFICATION-R001` | T-001 | T-004, T-007, T-013 | T-010 | Q-001 |
| `MEDULLA-LEAN-JUSTIFICATION-R002` | T-002 | T-005 | T-010 | Q-002 |
| `MEDULLA-LEAN-JUSTIFICATION-R003` | T-002 | T-008, T-009 | T-010 | Q-001, Q-003 |
| `MEDULLA-LEAN-JUSTIFICATION-R004` | — | T-006 | T-010 | Q-002 |
| `MEDULLA-LEAN-JUSTIFICATION-R005` | T-003 | T-008 | T-010 | Q-001 |
| `MEDULLA-LEAN-JUSTIFICATION-R006` | T-011 | — | T-010, T-011 | Q-001 |
| `MEDULLA-LEAN-JUSTIFICATION-R007` | T-001, T-014 | T-012 | T-010, T-014 | Q-001, Q-003 |
