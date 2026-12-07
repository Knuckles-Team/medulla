# Seam: lean_check receipt through the arbora door

Provider: lean-mcp CONN-LEAN-MCP-R001
Consumer: medulla MEDULLA-LEAN-JUSTIFICATION-R001
Consumer: medulla MEDULLA-LEAN-JUSTIFICATION-R007

The receipt seam row on the consumer side is `MEDULLA-LEAN-JUSTIFICATION-R007`.

## Wire shape

The engine POSTs the `lean_check` call as JSON to the arbora-door endpoint configured by `MEDULLA_LEAN_DOOR_URL`: the check target (`project_dir`, `file`, `declaration`) and the build request. The door routes the call to the lean-mcp connector; the connector runs the pinned Lean 4 toolchain inside its workspace (`LEAN_WORKSPACE_ROOT`) and answers with the seven-field receipt: `checker_id`, `toolchain_version`, `declaration`, `artifact_digest`, `axioms`, `has_sorry`, `verdict`. The engine holds the check-target references only — artifact ownership stays with the connector. The receipt lands through `Claims::RecordEvidence` (`MEDULLA-DECISION-ENGINE-R652.10`); the R006 `Proof` is a derived view served `WITH PROOF`.

## Refusal codes

Connector toolchain refusals: `TOOLCHAIN_MISMATCH`, `TOOLCHAIN_MISSING`; a run past `LEAN_TIMEOUT_S` is killed and refused `CHECK_TIMEOUT`. Tool-level refusals: `DECLARATION_NEEDS_FILE`, `DECLARATION_INVALID`, `FILE_NOT_FOUND`, `PROJECT_NOT_FOUND`, `PATH_OUTSIDE_WORKSPACE`, `TOO_MANY_DECLARATIONS`. The engine maps the toolchain group, `CHECK_TIMEOUT` and an unreachable or unconfigured door to `PROVER_UNAVAILABLE`; budget exhaustion stays `PROVER_BUDGET_EXCEEDED`; the tool-level group passes through to the caller as the connector's own typed errors — never prover refusal codes and never results (`MEDULLA-LEAN-JUSTIFICATION-R001`, `-R007`).

## Authoritative types

The receipt fields are authoritative in lean-mcp (`lean_mcp/receipt.py`, `CHECKER_ID = "lean4"`). The engine-side type is `ProofReceipt` anchored at `crates/medulla-types/src/proof.rs` and re-exported from `crates/medulla-decision-statistical-types/src/claims.rs` (`MEDULLA-DECISION-ENGINE-R652.10`); the checker vocabulary is pinned to `{"lean4"}` (`MEDULLA-LEAN-JUSTIFICATION-R007`). The toolchain pin is the SHA-256 of the trimmed `lean --version` output (`MEDULLA_LEAN_TOOLCHAIN_PIN`), an operational control and not a stored field.

## Test vectors

The served tests are the vectors: `tests/reasoning/test_lean_justification_served.py::test_proven_claim_round_trips_through_with_proof_and_epistemic_status` and `tests/packs/test_proof_payload_import.py::test_digest_mismatch_refuses_payload` run the engine against a stub HTTP door returning canned receipts. The connector side is proven by its own bound tests (`tests/test_check.py`, `tests/test_runner.py` in the lean-mcp repository) against the same receipt fields.
