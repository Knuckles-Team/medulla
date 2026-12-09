# MEDULLA-VERIFICATION-ARTIFACTS — Quickstart

The shortest served proof ingests one verification run's artifacts and asks the code-to-proof questions.

## Scenario

1. Index a small fixture code corpus with the Lean 4 dialect (`MEDULLA-REPO-INGEST-R012`).
2. Ingest one fixture verification run's artifacts: obligations, audit entries and request bindings.
3. Ask which theorems cover a fixture function, what assumptions underlie a proof, and what the derivation chain for a claim is.

## Commands

Run the proof for `MEDULLA-VERIFICATION-ARTIFACTS-R001` to `MEDULLA-VERIFICATION-ARTIFACTS-R004` (planned; design-gated):

```text
uv run pytest tests/verification_artifacts/test_audit_artifact_ingest.py tests/verification_artifacts/test_tcb_audit_entries.py tests/verification_artifacts/test_request_bindings.py tests/verification_artifacts/test_cross_language_mapping.py
```

The gate-discipline proof of `MEDULLA-VERIFICATION-ARTIFACTS-R005` is a unit test:

```text
uv run pytest tests/verification_artifacts/test_gate_discipline.py
```

No test runs before the owner's sequencing decision lands.
