# MEDULLA-LEAN-JUSTIFICATION — Data model

The entities the rows add or reshape. The receipt is one type at one anchor; the wire carries it; the evidence surface stores it.

## The receipt (the canonical record)

`ProofReceipt { checker_id, toolchain_version, declaration, artifact_digest, axioms, has_sorry, verdict }` and `ProofVerdict { pass, fail }` — anchored at `crates/medulla-types/src/proof.rs` beside the R006 `Proof`, re-exported from `crates/medulla-decision-statistical-types/src/claims.rs` (`MEDULLA-LEAN-JUSTIFICATION-R007` rule 2). Fields are the connector's receipt fields (`CONN-LEAN-MCP-R001`): `checker_id` answers the connector's `CHECKER_ID` (`lean4`); `artifact_digest` is 64 lower-case hex characters; `axioms` is sorted and deduplicated; a `pass` verdict never carries `has_sorry`. Validation (`Evidence::check` → `ProofReceipt::check`, `MEDULLA-DECISION-ENGINE-R652.10`): non-empty strings, the digest shape, the pass/sorry rule, and the pinned checker vocabulary `PROOF_CHECKER_IDS = {"lean4"}` — drift refuses `PROOF_RECEIPT_INVALID` (`MEDULLA-LEAN-JUSTIFICATION-R007` rule 3).

## The proof (the derived view)

`Proof { premises, generation, rule_digests }` — the R006 shape at `crates/medulla-types/src/proof.rs` (`MEDULLA-FEDERATED-QUERY-R006`). The justification instantiation: `premises = [theorem-statement digest, toolchain-version string]` (the version string is record-normative; the SHA-256 of the `lean --version` output is the deployment pin, an operational control and not a stored field), `generation` = the serving generation, `rule_digests` empty. Bound only from a passing, sorry-free receipt (`MEDULLA-LEAN-JUSTIFICATION-R003`).

## The check request and result (the port)

`CheckRequest { claim_id, theorem_statement, check_target, max_steps }` with `check_target = { project_dir, file, declaration }` — the `lean_check` arguments the engine holds as references only; artifact ownership stays with the connector (`MEDULLA-LEAN-JUSTIFICATION-R001`). `ProofCheck { theorem_digest, receipt }` — the statement digest is engine-computed; the receipt is the connector's verbatim; a budget-exhausted partial carries the statement digest and no receipt (`MEDULLA-LEAN-JUSTIFICATION-R004`). `ProverRefusal { code, detail }` — the closed code vocabulary (`CLAIM_NOT_DECIDABLE`, `PROVER_BUDGET_EXCEEDED`, `PROVER_UNAVAILABLE`, `PROOF_DIGEST_MISMATCH`, `PROOF_GENERATION_STALE`).

## The served wire

`JustifyClaimContent::Theorem { theorem_statement, check_target }` — the reviewed formalization plus the connector check target (`MEDULLA-LEAN-JUSTIFICATION-R002`). `JustifyClaimResult { claim_id, receipt, proof: Option<Proof> }` — the receipt always rides; `proof` binds only from a passing, sorry-free receipt (`MEDULLA-LEAN-JUSTIFICATION-R003`). The landing entity is the existing `Evidence { ..., proof: Option<ProofReceipt> }` written through `Claims::RecordEvidence` (`MEDULLA-DECISION-ENGINE-R652.10`); standing is derived, never stored (`MEDULLA-DECISION-ENGINE-R652.11`).

## The pack proof payload

One `prover#ProofPayload` individual per justification the pack declares: `claim`, `theoremStatement`, `theoremDigest` (claimed), `toolchainDigest` (claimed), `projectDir`, `file`, `declaration` (the connector check target) — `MEDULLA-LEAN-JUSTIFICATION-R005`. Verification: the claimed theorem digest against the SHA-256 of the named statement; the claimed toolchain digest against the SHA-256 of the receipt's trimmed `toolchain_version` the connector's check reports; a mismatch refuses the payload with `PROOF_DIGEST_MISMATCH`.

## No new stores

No table, no second store and no mirror type: the recorded receipt rides the existing evidence path (the claim statechart store, `MEDULLA-DECISION-ENGINE-R652.3`), and the standing is recomputed on every read (`MEDULLA-DECISION-ENGINE-R652.11`).
