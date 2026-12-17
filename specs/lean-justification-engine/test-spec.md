# MEDULLA-LEAN-JUSTIFICATION — Test specification

Governing spec: [spec.md](spec.md).

Test contract for the rows of `MEDULLA-LEAN-JUSTIFICATION`. Positive, negative, integration, and quality proof. Each test names its row and the acceptance scenario it proves.

## Positive

- **T-001** (`MEDULLA-LEAN-JUSTIFICATION-R001`): a known decidable claim (finite integer arithmetic) checks through the lean-mcp client adapter — a fake transport in unit tests, a stub HTTP door in the served tests — and returns the receipt-bound `ProofCheck` with the theorem digest and the connector's receipt bound (`crates/medulla-prover/src/port.rs::tests::exactly_one_backend_registers`, `crates/medulla-prover/src/lean_adapter.rs::tests::missing_toolchain_refuses_unavailable`). Proves US1 scenario 1.
- **T-002** (`MEDULLA-LEAN-JUSTIFICATION-R002`, `MEDULLA-LEAN-JUSTIFICATION-R003`): a decidable claim justified through `Method::JustifyClaim` returns the connector's receipt and the derived R006 proof; read `WITH PROOF`, the proof's premises and generation match the recorded proof; the claim-state standing surface reports `proven` (`tests/reasoning/test_lean_justification_served.py::test_proven_claim_round_trips_through_with_proof_and_epistemic_status` (L4)). Proves US1 scenarios 1–2.
- **T-003** (`MEDULLA-LEAN-JUSTIFICATION-R005`): a pack with one valid proof payload imports; the valid justification is recorded and served (`tests/packs/test_proof_payload_import.py::test_digest_mismatch_refuses_payload`). Proves US1 scenario 1 (import path).

## Negative

- **T-004** (`MEDULLA-LEAN-JUSTIFICATION-R001`): registering a second `ProverBackend` adapter refuses `PROVER_BACKEND_ALREADY_REGISTERED` (`crates/medulla-prover/src/port.rs::tests::a_second_adapter_registration_is_refused`). Proves edge case "two backends are never registered".
- **T-005** (`MEDULLA-LEAN-JUSTIFICATION-R002`): a testimony record and an empirical measurement claim both refuse `CLAIM_NOT_DECIDABLE`; their evidence classes are unchanged (`crates/medulla-prover/src/dispatch.rs::tests::testimony_and_measurement_claims_refuse_not_decidable`). Proves US2 scenario 1.
- **T-006** (`MEDULLA-LEAN-JUSTIFICATION-R004`): exhausting `reasoning.prover_max_steps` makes the dispatch pass refuse `PROVER_BUDGET_EXCEEDED` and hold a partial proof (statement digest, no receipt) that the served method never returns; the claim's evidence class is unchanged (`crates/medulla-prover/src/dispatch.rs::tests::exhausted_budget_returns_partial_proof`). Proves US2 scenario 2.
- **T-007** (`MEDULLA-LEAN-JUSTIFICATION-R001`): an absent door endpoint or toolchain pin, an unreachable door, a connector toolchain refusal (`TOOLCHAIN_MISMATCH`, `TOOLCHAIN_MISSING`), a `CHECK_TIMEOUT`, or a receipt whose toolchain version does not verify against the pin all refuse `PROVER_UNAVAILABLE`; prior justification state is served unchanged and no door call is made when the pin or endpoint is absent (`crates/medulla-prover/src/lean_adapter.rs::tests::missing_toolchain_refuses_unavailable`). Proves US3 scenario 2.
- **T-008** (`MEDULLA-LEAN-JUSTIFICATION-R003`, `MEDULLA-LEAN-JUSTIFICATION-R005`, `MEDULLA-LEAN-JUSTIFICATION-R007`): a digest-mismatched proof payload is refused at import with `PROOF_DIGEST_MISMATCH`; no served surface reports it proven. A `sorry`-marked proof is NOT a digest mismatch: it travels as its receipt (`verdict: fail`, `has_sorry: true`), records as-is, and the standing reads `unproven` (`tests/packs/test_proof_payload_import.py::test_digest_mismatch_refuses_payload`). Proves edge case "sorry-marked proof" and US2 scenario 3.
- **T-009** (`MEDULLA-LEAN-JUSTIFICATION-R003`): a stale-generation read refuses `PROOF_GENERATION_STALE` and does not silently drop the claim to unproven (`tests/reasoning/test_lean_justification_served.py::test_proven_claim_round_trips_through_with_proof_and_epistemic_status` (L4)). Proves edge case "stale generation".
- **T-012** (`MEDULLA-LEAN-JUSTIFICATION-R007`): a receipt whose `checker_id` is outside the pinned vocabulary (`lean4-kernel`) refuses `PROOF_RECEIPT_INVALID` at the evidence write; `lean4` passes the pin (`crates/medulla-decision-statistical-types/src/claims.rs::tests::proof_receipt_round_trips_and_refuses_invalid`). Proves edge case "checker vocabulary".
- **T-013** (`MEDULLA-LEAN-JUSTIFICATION-R001`): the connector's tool-level refusals (`FILE_NOT_FOUND`, `PATH_OUTSIDE_WORKSPACE`, `DECLARATION_INVALID`, ...) pass through to the caller as the connector's own typed errors — never prover refusal codes and never results (adapter unit tests through the fake transport, (planned)). Proves US2 scenario 4.

## Integration

- **T-010** (`MEDULLA-LEAN-JUSTIFICATION-R001`–`MEDULLA-LEAN-JUSTIFICATION-R007`, L4 journey): import a research pack whose claims mix decidable arithmetic, testimony, and empirical measurements; justify; read `WITH PROOF` and the claim-state standing surfaces; assert the decidable claims are `PROVEN` through their landed receipts, the testimony/empirical claims keep their classes, and tenant isolation holds across two tenants. Proves US1 scenarios 1–3 and US2 scenario 1 end to end.
- **T-011** (`MEDULLA-LEAN-JUSTIFICATION-R006`, `MEDULLA-DECISION-ENGINE-R034`): a `PROVEN` result contradicting a stored belief records the proof as evidence and yields a retraction proposal only; no automatic retraction without the separate authorization step (`crates/medulla-epistemic/src/evidence.rs::tests::verdict_mapping_is_total_and_additive`). Proves US3 scenario 1.
- **T-014** (`MEDULLA-LEAN-JUSTIFICATION-R007`, L4): the served justification journey consumes the connector-produced receipt end to end against a stub door — the receipt is the connector's (`checker_id` `lean4`, the connector's real axioms), no test-fabricated axiom fixture exists, and a failing receipt from the same door records with the standing reading `unproven` (`tests/reasoning/test_lean_justification_served.py::test_proven_claim_round_trips_through_with_proof_and_epistemic_status`). Proves SC-004.

## Quality and release proof

- **Q-001** (`SC-002`): no-duplicate-authority check — one prover port, one client adapter, one receipt type (one anchor, no mirror), one proof shape (`MEDULLA-FEDERATED-QUERY-R006`), one budget counter family (`MEDULLA-FEDERATED-QUERY-R001`/`R003`), one retraction authority (`MEDULLA-DECISION-ENGINE-R034`), and the engine spawns no `lean` or `lake` process.
- **Q-002** (`SC-001`): the three bound tests (T-002, T-005, T-006) pass.
- **Q-003** (`SC-003`): T-008 passes — no mismatched proof is ever served proven, and no sorry receipt is ever refused with `PROOF_DIGEST_MISMATCH`.
- **Q-004**: repo gates green (`cargo clippy --workspace --all-targets -- -D warnings`, `cargo fmt --check`, the test suite, `scripts/check_generated_parity.py`, `scripts/check_public_specs.py`); no private document or local workspace path is required to build or verify.

## Failure modes

| Row | Invalid input | Missing dependency | Concurrency or race | Partial failure | Retry and idempotency | Timeout or limit | Authz boundary | Upgrade, migration, rollback |
|---|---|---|---|---|---|---|---|---|
| `MEDULLA-LEAN-JUSTIFICATION-R001` | MEDULLA-LEAN-JUSTIFICATION-R001 | MEDULLA-LEAN-JUSTIFICATION-R001 | n/a: each check is one independent request | MEDULLA-LEAN-JUSTIFICATION-R001 | n/a: a check has no side effect, so a repeat is safe | MEDULLA-LEAN-JUSTIFICATION-R004 | MEDULLA-LEAN-JUSTIFICATION-R001 (the connector enforces its workspace boundary; the door call carries no credential, decided D-5) | n/a: no stored format changes |
| `MEDULLA-LEAN-JUSTIFICATION-R002` | MEDULLA-LEAN-JUSTIFICATION-R002 | n/a: dispatch is a pure function of the claim | n/a: dispatch holds no state | n/a: dispatch either selects the backend or refuses | n/a: dispatch is pure | n/a: dispatch does no unbounded work | MEDULLA-LEAN-JUSTIFICATION-R002 (the served method requires the `reasoning:run` scope) | n/a: no stored format changes |
| `MEDULLA-LEAN-JUSTIFICATION-R003` | MEDULLA-LEAN-JUSTIFICATION-R007 | MEDULLA-LEAN-JUSTIFICATION-R001 | MEDULLA-LEAN-JUSTIFICATION-R003 | MEDULLA-LEAN-JUSTIFICATION-R003 | n/a: the handler writes nothing, so a repeat is safe | MEDULLA-LEAN-JUSTIFICATION-R004 | n/a: recording goes through the claims handler under the caller's scopes | n/a: the receipt type is the anchored type of MEDULLA-LEAN-JUSTIFICATION-R007 |
| `MEDULLA-LEAN-JUSTIFICATION-R004` | n/a: the knob is validated against its bounds at load | n/a: the knob has a default | n/a: the meter is per request | MEDULLA-LEAN-JUSTIFICATION-R004 | n/a: an exhausted request changes no state | MEDULLA-LEAN-JUSTIFICATION-R004 | n/a: the budget applies to every caller alike, and the served method needs `reasoning:run` | n/a: no stored format changes |
| `MEDULLA-LEAN-JUSTIFICATION-R005` | MEDULLA-LEAN-JUSTIFICATION-R005 | MEDULLA-LEAN-JUSTIFICATION-R001 | n/a: payload verification is a function of the payloads and the backend receipts; commit ordering belongs to the typed-packs import | MEDULLA-LEAN-JUSTIFICATION-R005 | n/a: verification has no side effect; commit idempotency belongs to the typed-packs import | MEDULLA-LEAN-JUSTIFICATION-R004 | n/a: pack import authority belongs to the typed-packs import | n/a: the payload type is added to the pack vocabulary |
| `MEDULLA-LEAN-JUSTIFICATION-R006` | n/a: the verdict domain is a closed enum | n/a: the mapping is total over the enum | n/a: the mapping is pure | n/a: the mapping is pure | n/a: the mapping is pure | n/a: the mapping does constant work | n/a: retraction stays with the separate authorization step | n/a: adding a verdict extends the total mapping test |
| `MEDULLA-LEAN-JUSTIFICATION-R007` | MEDULLA-LEAN-JUSTIFICATION-R007 | n/a: the receipt type has one anchor | n/a: the claims handler is the single writer | MEDULLA-LEAN-JUSTIFICATION-R007 | n/a: recording the same receipt again is refused by the claims path | n/a: the receipt size is fixed by its fields | MEDULLA-LEAN-JUSTIFICATION-R007 | n/a: the receipt keeps one type across wire and store |
| `MEDULLA-LEAN-JUSTIFICATION-R008.1` | n/a: malformed model content is refused by the toolchain pin before any theorem runs | n/a: the theorem has no row dependency; the justification rows it proves own their inputs | n/a: the edge binding is a pure function of the recorded and current hash | n/a: a failed theorem fails the run; nothing partial lands | n/a: the check is deterministic over the model content | n/a: the check budget is set by the formal-verification family's pin row | n/a: a CI and test surface with no tenant scope | MEDULLA-LEAN-JUSTIFICATION-R008.1 (a covered-content change stales the verdict through the same binding) |
| `MEDULLA-LEAN-JUSTIFICATION-R008.2` | n/a: malformed model content is refused by the toolchain pin before any theorem runs | n/a: the theorem has no row dependency; the justification rows it proves own their inputs | n/a: the standing predicate is a pure function of the recorded and current hash | n/a: a failed theorem fails the run; nothing partial lands | n/a: the check is deterministic over the model content | n/a: the check budget is set by the formal-verification family's pin row | n/a: a CI and test surface with no tenant scope | MEDULLA-LEAN-JUSTIFICATION-R008.2 (a covered-content change stales the verdict through the same binding) |
| `MEDULLA-LEAN-JUSTIFICATION-R009.1` | MEDULLA-LEAN-JUSTIFICATION-R009.1. | MEDULLA-LEAN-JUSTIFICATION-R009.1. | n/a: parsing is per response. | n/a: the row returns a value or refuses. | n/a: a repeat with the same input gives the same result. | MEDULLA-LEAN-JUSTIFICATION-R004. | MEDULLA-LEAN-JUSTIFICATION-R001. | n/a: no stored format changes. |
| `MEDULLA-LEAN-JUSTIFICATION-R009.2` | MEDULLA-LEAN-JUSTIFICATION-R009.2. | MEDULLA-LEAN-JUSTIFICATION-R009.2. | n/a: the claims handler is the single writer of claim state. | MEDULLA-LEAN-JUSTIFICATION-R009.2. | n/a: a repeat with the same input gives the same result. | n/a: the work is bounded by the knobs and budgets of the row. | n/a: recording rides the scopes of the claims handler. | n/a: no stored format changes. |
| `MEDULLA-LEAN-JUSTIFICATION-R009.3` | MEDULLA-LEAN-JUSTIFICATION-R009.3. | MEDULLA-LEAN-JUSTIFICATION-R009.3. | n/a: the set is read from the environment at start. | n/a: the row returns a value or refuses. | n/a: a repeat with the same input gives the same result. | n/a: a membership test takes no deadline. | n/a: the row checks no principal. | n/a: no stored format changes. |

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

## Row test entries

- `MEDULLA-LEAN-JUSTIFICATION-R008.1`: `tests/formal/test_proves_edge.py::test_stale_edge_never_reports_proven` (planned): the theorem checks against the current model content; a planted stale edge is rejected with FORMAL_PROOF_STALE.
- `MEDULLA-LEAN-JUSTIFICATION-R008.2`: `tests/formal/test_proof_carrying_answers.py::test_standing_reads_proven_only_while_current` (planned): the theorem checks against the current model content; a planted stale standing is rejected with FORMAL_PROOF_STALE.

## Network claims tests

- **T-015** (`MEDULLA-LEAN-JUSTIFICATION-R009.1`): Tests parse a full response, a response with an assumed claim and a proved claim with a failing receipt. (`crates/medulla-prover/src/network_adapter.rs::tests::a_proved_claim_without_a_passing_receipt_refuses`) (planned).
- **T-016** (`MEDULLA-LEAN-JUSTIFICATION-R009.2`): Tests record a proved claim (PROVEN), a checked claim and an assumed claim (never PROVEN). (`crates/medulla-epistemic/src/claims.rs::tests::a_checked_claim_never_grants_proven_standing`) (planned).

## Toolchain set tests

- **T-017** (`MEDULLA-LEAN-JUSTIFICATION-R009.3`): Tests record a pin receipt, an accepted older receipt and an unknown receipt. They also start the engine with a pin outside the set. (`crates/medulla-prover/src/lean_adapter.rs::tests::a_receipt_from_an_accepted_older_toolchain_is_recorded_and_flagged_not_pin`) (planned).
