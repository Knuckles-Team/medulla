# Seam: proof-check job and checker receipt

Provider: lean-mcp CONN-LEAN-MCP-R001
Consumer: medulla MEDULLA-LEAN-JUSTIFICATION-R004
Consumer: medulla MEDULLA-LEAN-JUSTIFICATION-R001
Consumer: medulla MEDULLA-LEAN-JUSTIFICATION-R012

The receipt seam rows on the consumer side are `MEDULLA-LEAN-JUSTIFICATION-R007` and `MEDULLA-LEAN-JUSTIFICATION-R012`.

## Direction

The engine never calls the connector or the door. A checker worker, built on the lean-mcp connector and registered as a worker on a host that declares the heavy capability `proof_check`, pulls work from the engine and submits receipts to it: `AnalyticsJob` `WorkerClaim` (capabilities include `proof_check`) → it runs `lean_check` on the job's check target → `AnalyticsJob` `WorkerProofReceipt`, or `WorkerFail` with the connector's code. The worker's principal holds the `analytics:worker` authority.

## Wire shape

The claimed job carries `claim_id`, `theorem_statement`, `statement_digest`, `check_target { project_dir, file, declaration }` and `generation`. The receipt carries `checker_id` (`lean4`), `toolchain_version`, `toolchain_digest` (lowercase-hex SHA-256 of the trimmed `toolchain_version` string (the bare version, `4.37.1` for the pinned release, that the connector extracts from `lean --version`)), `declaration`, `statement_digest` (copied from the job), `type_digest` (lowercase-hex SHA-256 of the declaration's elaborated type rendering), `artifact_digest`, `axioms` (every axiom `#print axioms` reports), `has_sorry`, `verdict` and `checker_run_id` (1 to 128 printable characters).

## Refusal codes

Engine refusals of a receipt: `PROOF_CHECKER_NOT_ADMITTED`, `PROOF_STATEMENT_MISMATCH`, `PROOF_DECLARATION_MISMATCH`, `PROOF_TYPE_MISMATCH`, `PROOF_TOOLCHAIN_MISMATCH`, `PROOF_RECEIPT_INVALID`, and the job store's lease refusals. Connector codes (`CHECK_TIMEOUT`, `TOOLCHAIN_MISMATCH`, `TOOLCHAIN_MISSING`, `DECLARATION_NEEDS_FILE`, `DECLARATION_INVALID`, `FILE_NOT_FOUND`, `PROJECT_NOT_FOUND`, `PATH_OUTSIDE_WORKSPACE`, `TOO_MANY_DECLARATIONS`) travel as the `reason_code` of `WorkerFail`.

## Provider rows the connector needs

The connector side is not specified here. It needs: a worker loop that registers, claims `proof_check` jobs and submits receipts through the engine's job surface; the elaborated type digest and its canonical rendering, with the rule that a claim's theorem statement is that rendering; the toolchain digest; and the checker run id. Each is a `CONN-LEAN-MCP` row in the lean-mcp repository.

## Authoritative types

`ProofReceipt` at `crates/medulla-types/src/proof.rs` (`MEDULLA-DECISION-ENGINE-R652.10`, `MEDULLA-LEAN-JUSTIFICATION-R007`); `JobKind::ProofCheck` and `JobOp::WorkerProofReceipt` at `crates/medulla-work-types/src/jobs.rs`. The toolchain pin is the engine's configuration `MEDULLA_LEAN_TOOLCHAIN_PIN`, never a receipt value.

## Test vectors

`crates/medulla-prover/src/job.rs::tests::each_receipt_binding_refuses_with_its_code` holds the binding vectors; `tests/reasoning/test_lean_justification_served.py::test_proven_claim_round_trips_through_with_proof_and_epistemic_status` plays the worker end to end.
