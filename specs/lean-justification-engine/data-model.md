# MEDULLA-LEAN-JUSTIFICATION — Data model

The entities the rows add or reshape. The receipt is one type at one anchor; the job surface, the wire and the evidence surface carry it.

## The receipt (the canonical record)

`ProofReceipt { checker_id, toolchain_version, toolchain_digest, declaration, statement_digest, type_digest, artifact_digest, axioms, has_sorry, verdict, checker_run_id }` and `ProofVerdict { pass, fail }`, anchored at `crates/medulla-types/src/proof.rs` beside the R006 `Proof` and re-exported from `crates/medulla-decision-statistical-types/src/claims.rs` (`MEDULLA-LEAN-JUSTIFICATION-R007` rule 2). `statement_digest`, `type_digest`, `toolchain_digest` and `checker_run_id` carry `serde(default)`: a receipt recorded before them decodes with empty fields, and `ProofReceipt::is_proven` reads it unproven (`MEDULLA-LEAN-JUSTIFICATION-R009`). Validation: `ProofReceipt::check` (non-empty strings, the digest shape, the pass/sorry rule, the pinned checker vocabulary `{"lean4"}`). Binding to a job: `medulla_prover::admit_receipt` (`MEDULLA-LEAN-JUSTIFICATION-R012`).

## The one predicate

`ProofReceipt::is_passing` (`check()` passes, verdict `pass`, no `sorry`) and `ProofReceipt::is_proven` (passing, the four binding fields non-empty, every axiom in `PROOF_STANDARD_AXIOMS`) at `crates/medulla-types/src/proof.rs` (`MEDULLA-LEAN-JUSTIFICATION-R009`).

## The proof (the derived view)

`Proof { premises, generation, rule_digests }` — the R006 shape (`MEDULLA-FEDERATED-QUERY-R006`). The justification instantiation: `premises = [statement digest, toolchain-version string]`, `generation` = the job's recorded serving generation, `rule_digests` empty. Bound only when `is_proven` holds (`MEDULLA-LEAN-JUSTIFICATION-R003`).

## The proof-check job

`JobKind::ProofCheck { claim_id, theorem_statement, statement_digest, check_target, generation, tenant_scope, agent }` in `crates/medulla-work-types/src/jobs.rs`, `required_capabilities = ["proof_check"]` (`HeavyCapability::ProofCheck`, added by `MEDULLA-LEAN-JUSTIFICATION-R001`). `check_target = { project_dir, file, declaration }` — references into the connector workspace only. Submission of the receipt: `JobOp::WorkerProofReceipt { job_id, worker_instance, lease_epoch, receipt }`. Published output row: `{ receipt, proof: Option<Proof> }` (`MEDULLA-LEAN-JUSTIFICATION-R001`, `-R003`, `-R012`).

## The engine's toolchain record

`ToolchainPin` (`crates/medulla-prover/src/job.rs`): the 64 lowercase-hex SHA-256 of the trimmed `toolchain_version` string (the bare version, `4.37.1` for the pinned release, that the connector extracts from `lean --version`), from `MEDULLA_LEAN_TOOLCHAIN_PIN`. A receipt's `toolchain_digest` is compared with it; it is never derived from a receipt.

## The served wire

`JustifyClaimContent::Theorem { theorem_statement, check_target }` (`MEDULLA-LEAN-JUSTIFICATION-R002`). `JustifyClaimResult { claim_id, job_id, statement_digest }` (`MEDULLA-LEAN-JUSTIFICATION-R003`). Landing: `ClaimOp::RecordEvidence { ..., proof_job: Option<String> }`; the `Claims` handler copies the receipt from the succeeded job into `Evidence { ..., proof: Option<ProofReceipt> }` (`MEDULLA-DECISION-ENGINE-R652.10`).

## The pack proof payload

One `prover#ProofPayload` individual per justification the pack declares: `claim`, `theoremStatement`, `theoremDigest` (claimed), `toolchainDigest` (claimed), `projectDir`, `file`, `declaration` (`MEDULLA-LEAN-JUSTIFICATION-R005`). Both claimed digests verify at import without a checker; a verified payload enqueues one proof-check job.

## The audit record

One operation-audit record per answered `JustifyClaim` and per answered `WorkerProofReceipt`: op, principal, tenant, `params_sha256`, outcome code; no theorem text (`MEDULLA-LEAN-JUSTIFICATION-R010`).
