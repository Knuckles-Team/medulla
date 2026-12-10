# MEDULLA-LEAN-JUSTIFICATION — Test specification

Governing spec: [spec.md](spec.md).

Test contract for the rows of `MEDULLA-LEAN-JUSTIFICATION`. Positive, negative, integration, and quality proof. Each test names its row and the acceptance scenario it proves.

## Positive

- **T-001** (`MEDULLA-LEAN-JUSTIFICATION-R001`): a decidable theorem becomes one `ProofCheck` job requiring `proof_check`, carrying the engine-computed statement digest and the check target; `JustifyClaim` returns its job reference before any worker exists (`crates/medulla-prover/src/job.rs::tests::a_theorem_becomes_one_proof_check_job` (planned), `crates/medulla-h-jobs/src/jobs/proof_check.rs::tests::justify_claim_enqueues_and_returns_the_job_reference` (planned)). Proves US1 scenario 1.
- **T-002** (`MEDULLA-LEAN-JUSTIFICATION-R002`, `MEDULLA-LEAN-JUSTIFICATION-R003`): a decidable claim justified through `Method::JustifyClaim`, checked by a test worker through `WorkerClaim` and `WorkerProofReceipt`, recorded by `proof_job`, reads `proven` and returns the bound proof `WITH PROOF` (`tests/reasoning/test_lean_justification_served.py::test_proven_claim_round_trips_through_with_proof_and_epistemic_status` (L4)). Proves US1 scenarios 1–2.
- **T-003** (`MEDULLA-LEAN-JUSTIFICATION-R005`): a pack with one valid proof payload imports with that payload pending under its job id (`tests/packs/test_proof_payload_import.py::test_digest_mismatch_refuses_payload`). Proves US1 scenario 1 (import path).
- **T-015** (`MEDULLA-LEAN-JUSTIFICATION-R009`): `is_proven` holds for a passing, sorry-free, fully bound receipt over the standard axioms only (`crates/medulla-types/src/proof.rs::tests::is_proven_needs_pass_no_sorry_bindings_and_standard_axioms`). Proves US1 scenario 2.

## Negative

- **T-005** (`MEDULLA-LEAN-JUSTIFICATION-R002`): a testimony record and an empirical measurement claim both refuse `CLAIM_NOT_DECIDABLE`; no job is admitted and their evidence classes are unchanged (`crates/medulla-prover/src/dispatch.rs::tests::testimony_and_measurement_claims_refuse_not_decidable`). Proves US2 scenario 1.
- **T-006** (`MEDULLA-LEAN-JUSTIFICATION-R004`): exhausting `reasoning.prover_max_steps` refuses `PROVER_BUDGET_EXCEEDED` and admits no job (`crates/medulla-prover/src/dispatch.rs::tests::exhausted_budget_returns_partial_proof`). Proves US2 scenario 2.
- **T-007** (`MEDULLA-LEAN-JUSTIFICATION-R001`): an absent or malformed toolchain pin refuses `PROVER_UNAVAILABLE` and enqueues nothing; the served `Submit` refuses a `ProofCheck` job (`crates/medulla-prover/src/job.rs::tests::an_absent_or_malformed_pin_refuses_unavailable` (planned), `crates/medulla-h-jobs/src/jobs/proof_check.rs::tests::served_submit_refuses_a_proof_check_job` (planned)). Proves US3 scenario 2.
- **T-008** (`MEDULLA-LEAN-JUSTIFICATION-R005`, `MEDULLA-LEAN-JUSTIFICATION-R007`): a claimed-digest mismatch refuses the payload `PROOF_DIGEST_MISMATCH` without a checker; a `sorry` receipt is never refused with it — it publishes with no proof and reads `unproven` (`crates/medulla-prover/src/proof_payload.rs::tests::a_mismatched_digest_refuses_and_a_verified_payload_is_admitted`). Proves US2 scenario 3.
- **T-009** (`MEDULLA-LEAN-JUSTIFICATION-R003`): a stale asserted generation refuses `PROOF_GENERATION_STALE` before enqueue (`tests/reasoning/test_lean_justification_served.py::test_proven_claim_round_trips_through_with_proof_and_epistemic_status` (L4)). Proves edge case "stale generation".
- **T-012** (`MEDULLA-LEAN-JUSTIFICATION-R007`): a receipt whose `checker_id` is `lean4-kernel` refuses `PROOF_RECEIPT_INVALID`; `lean4` passes (`crates/medulla-types/src/proof.rs::tests::receipt_check_pins_the_checker_vocabulary`). Proves edge case "checker vocabulary".
- **T-016** (`MEDULLA-LEAN-JUSTIFICATION-R008`): each binding refuses with its code — statement digest, declaration, type digest, toolchain digest against the engine pin (a receipt naming its own matching digest is still refused when it differs from the pin), malformed run id (`crates/medulla-prover/src/job.rs::tests::each_receipt_binding_refuses_with_its_code` (planned)). Proves US2 scenario 3.
- **T-017** (`MEDULLA-LEAN-JUSTIFICATION-R008`): a receipt from a caller without `analytics:worker`, from an unregistered worker, or from a host that does not declare `proof_check` refuses `PROOF_CHECKER_NOT_ADMITTED` and changes no job state (`crates/medulla-h-jobs/src/jobs/proof_check.rs::tests::a_receipt_from_an_unadmitted_caller_refuses` (planned)). Proves US2 scenario 4.
- **T-018** (`MEDULLA-LEAN-JUSTIFICATION-R009`): a passing receipt resting on a user axiom binds no proof and reads `unproven` (`crates/medulla-prover/src/port.rs::tests::a_receipt_on_a_user_axiom_binds_no_proof`). Proves US1 scenario 2.

## Integration

- **T-010** (`MEDULLA-LEAN-JUSTIFICATION-R001`–`MEDULLA-LEAN-JUSTIFICATION-R010`, L4 journey): import a research pack whose claims mix decidable arithmetic, testimony and empirical measurements; justify; a test worker checks the pending jobs; record by `proof_job`; read `WITH PROOF` and the standing surfaces; assert the decidable claims are `proven`, the others keep their classes, and tenant isolation holds across two tenants. Proves US1 scenarios 1–3 and US2 scenario 1.
- **T-011** (`MEDULLA-LEAN-JUSTIFICATION-R006`, `MEDULLA-DECISION-ENGINE-R034`): a `PROVEN` result contradicting a stored belief records the proof as evidence and yields a retraction proposal only (`crates/medulla-epistemic/src/evidence.rs::tests::verdict_mapping_is_total_and_additive`). Proves US3 scenario 1.
- **T-019** (`MEDULLA-LEAN-JUSTIFICATION-R010`): one operation-audit record per answered `JustifyClaim` and per answered `WorkerProofReceipt`, refused answers included, with no theorem text (`crates/medulla-h-jobs/src/jobs/proof_check.rs::tests::requests_and_receipts_are_audited` (planned)). Proves SC-005.

## Quality and release proof

- **Q-001** (`SC-002`): one receipt type (one anchor, no mirror), one "is proven" predicate, one proof shape (`MEDULLA-FEDERATED-QUERY-R006`), one budget counter family, one retraction authority (`MEDULLA-DECISION-ENGINE-R034`), one job queue; the engine opens no outbound connection for a check and spawns no `lean` or `lake` process.
- **Q-002** (`SC-001`): the bound tests T-002, T-005 and T-006 pass.
- **Q-003** (`SC-003`): T-008 and T-016 pass.
- **Q-004**: repo gates green (`cargo clippy --workspace --all-targets -- -D warnings`, `cargo fmt --check`, the test suite, `scripts/check_generated_parity.py`, `scripts/check_public_specs.py`).

## Coverage map

| Row | Positive | Negative | Integration | Quality |
|---|---|---|---|---|
| `MEDULLA-LEAN-JUSTIFICATION-R001` | T-001 | T-007 | T-010 | Q-001 |
| `MEDULLA-LEAN-JUSTIFICATION-R002` | T-002 | T-005 | T-010 | Q-002 |
| `MEDULLA-LEAN-JUSTIFICATION-R003` | T-002 | T-009 | T-010 | Q-001 |
| `MEDULLA-LEAN-JUSTIFICATION-R004` | — | T-006 | T-010 | Q-002 |
| `MEDULLA-LEAN-JUSTIFICATION-R005` | T-003 | T-008 | T-010 | Q-003 |
| `MEDULLA-LEAN-JUSTIFICATION-R006` | T-011 | — | T-010, T-011 | Q-001 |
| `MEDULLA-LEAN-JUSTIFICATION-R007` | T-002 | T-012 | T-010 | Q-001 |
| `MEDULLA-LEAN-JUSTIFICATION-R008` | T-002 | T-016, T-017 | T-010 | Q-003 |
| `MEDULLA-LEAN-JUSTIFICATION-R009` | T-015 | T-018 | T-010 | Q-001 |
| `MEDULLA-LEAN-JUSTIFICATION-R010` | T-019 | T-017 | T-010 | Q-001 |

## Failure modes

| Row | Invalid input | Missing dependency | Concurrency or race | Partial failure | Retry and idempotency | Timeout or limit | Authz boundary | Upgrade, migration, rollback |
|---|---|---|---|---|---|---|---|---|
| `MEDULLA-LEAN-JUSTIFICATION-R001` | `MEDULLA-LEAN-JUSTIFICATION-R002` | `MEDULLA-LEAN-JUSTIFICATION-R001` | n/a: each request enqueues its own job in one store transaction | n/a: the enqueue is one store transaction | n/a: the job store's batch idempotency applies | `MEDULLA-LEAN-JUSTIFICATION-R004` | `MEDULLA-LEAN-JUSTIFICATION-R010` | n/a: no stored shape changes |
| `MEDULLA-LEAN-JUSTIFICATION-R002` | `MEDULLA-LEAN-JUSTIFICATION-R002` | n/a: a pure function | n/a: a pure function | n/a: a pure function | n/a: a pure function | `MEDULLA-LEAN-JUSTIFICATION-R004` | n/a: no authority decision | n/a: no stored shape |
| `MEDULLA-LEAN-JUSTIFICATION-R003` | `MEDULLA-LEAN-JUSTIFICATION-R003` | `MEDULLA-LEAN-JUSTIFICATION-R001` | `MEDULLA-LEAN-JUSTIFICATION-R008` | n/a: publication is one job transition | `MEDULLA-LEAN-JUSTIFICATION-R008` | `MEDULLA-LEAN-JUSTIFICATION-R004` | `MEDULLA-LEAN-JUSTIFICATION-R008` | `MEDULLA-LEAN-JUSTIFICATION-R008` |
| `MEDULLA-LEAN-JUSTIFICATION-R004` | n/a: the knob is bounds-checked at startup | n/a: no dependency | n/a: one meter per request | n/a: nothing is enqueued on exhaustion | n/a: a refusal writes nothing | `MEDULLA-LEAN-JUSTIFICATION-R004` | n/a: no authority decision | n/a: no stored shape |
| `MEDULLA-LEAN-JUSTIFICATION-R005` | `MEDULLA-LEAN-JUSTIFICATION-R005` | `MEDULLA-LEAN-JUSTIFICATION-R001` | n/a: the import holds the tenant pack lock | `MEDULLA-LEAN-JUSTIFICATION-R005` | n/a: the import path's idempotency applies | `MEDULLA-LEAN-JUSTIFICATION-R004` | `MEDULLA-LEAN-JUSTIFICATION-R010` | n/a: no stored shape changes |
| `MEDULLA-LEAN-JUSTIFICATION-R006` | n/a: a total mapping | n/a: no dependency | n/a: a pure mapping | n/a: a pure mapping | n/a: a pure mapping | n/a: no bound applies | n/a: no authority decision | n/a: no stored shape |
| `MEDULLA-LEAN-JUSTIFICATION-R007` | `MEDULLA-LEAN-JUSTIFICATION-R007` | n/a: a type rule | n/a: a type rule | n/a: a type rule | n/a: a type rule | n/a: no bound applies | `MEDULLA-LEAN-JUSTIFICATION-R008` | `MEDULLA-LEAN-JUSTIFICATION-R009` |
| `MEDULLA-LEAN-JUSTIFICATION-R008` | `MEDULLA-LEAN-JUSTIFICATION-R008` | `MEDULLA-LEAN-JUSTIFICATION-R001` | `MEDULLA-LEAN-JUSTIFICATION-R008` | n/a: a refusal changes no job state | `MEDULLA-LEAN-JUSTIFICATION-R008` | `MEDULLA-LEAN-JUSTIFICATION-R004` | `MEDULLA-LEAN-JUSTIFICATION-R008` | `MEDULLA-LEAN-JUSTIFICATION-R009` |
| `MEDULLA-LEAN-JUSTIFICATION-R009` | `MEDULLA-LEAN-JUSTIFICATION-R009` | n/a: a pure predicate | n/a: a pure predicate | n/a: a pure predicate | n/a: a pure predicate | n/a: no bound applies | n/a: no authority decision | `MEDULLA-LEAN-JUSTIFICATION-R009` |
| `MEDULLA-LEAN-JUSTIFICATION-R010` | n/a: the record is built from verified fields | `MEDULLA-LEAN-JUSTIFICATION-R010` | n/a: the audit writer serializes appends | `MEDULLA-LEAN-JUSTIFICATION-R010` | n/a: each answer appends once | n/a: no bound applies | `MEDULLA-LEAN-JUSTIFICATION-R010` | n/a: no stored shape changes |
