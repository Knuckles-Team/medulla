# MEDULLA-LEAN-JUSTIFICATION — Quickstart

The shortest served proof of the capability, for the served behaviour rows
(`MEDULLA-LEAN-JUSTIFICATION-R001`, `-R002`, `-R003`, `-R005`).

## Scenario

1. Start one engine with the door endpoint configured (`MEDULLA_LEAN_DOOR_URL`
   pointing at the stub HTTP door of the test) and the toolchain pin set
   (`MEDULLA_LEAN_TOOLCHAIN_PIN`).
2. Propose a claim, justify its decidable theorem content through
   `Method::JustifyClaim`, and record the returned receipt through
   `Method::Claims` `RecordEvidence`.
3. Read the claim back: the standing reads `proven`, `WITH PROOF` returns the
   derived R006 proof, and a testimony claim refuses `CLAIM_NOT_DECIDABLE`.

## Test command

```text
python3 -m pytest tests/reasoning/test_lean_justification_served.py::test_proven_claim_round_trips_through_with_proof_and_epistemic_status
python3 -m pytest tests/packs/test_proof_payload_import.py::test_digest_mismatch_refuses_payload
```

Both tests run the engine as a dedicated served instance with a stub HTTP door
returning canned receipts — the journey is deterministic without the Lean
toolchain, and the session server is untouched. The Rust-side proofs are the
crate unit tests of `crates/medulla-prover` (fake transport) and
`crates/medulla-decision-statistical-types` (receipt validation):

```text
cargo test -p medulla-prover
cargo test -p medulla-decision-statistical-types
```
