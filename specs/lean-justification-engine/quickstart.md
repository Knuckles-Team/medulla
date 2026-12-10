# MEDULLA-LEAN-JUSTIFICATION — Quickstart

The shortest served proof of the capability, for the served behaviour rows
(`MEDULLA-LEAN-JUSTIFICATION-R001`, `-R003`, `-R005`, `-R008`).

## Scenario

1. Start one engine with the toolchain pin set (`MEDULLA_LEAN_TOOLCHAIN_PIN`)
   and one host that declares the heavy capability `proof_check`.
2. Propose a claim and justify its decidable theorem content through
   `Method::JustifyClaim`: the response is a job reference, at once.
3. Play the checker worker: register on the declaring host, `WorkerClaim` the
   job with `proof_check`, and submit a bound receipt with `WorkerProofReceipt`.
4. Record the receipt with `Method::Claims` `RecordEvidence{proof_job}` and read
   the claim back: the standing reads `proven` and `WITH PROOF` returns the
   derived R006 proof.

## Test command

```text
python3 -m pytest tests/reasoning/test_lean_justification_served.py::test_proven_claim_round_trips_through_with_proof_and_epistemic_status
python3 -m pytest tests/packs/test_proof_payload_import.py::test_digest_mismatch_refuses_payload
cargo test -p medulla-prover
cargo test -p medulla-types proof
```
