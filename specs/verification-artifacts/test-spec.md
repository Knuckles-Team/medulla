# MEDULLA-VERIFICATION-ARTIFACTS — Test specification

Design-gated family: every test below is planned and bound to a requirement-level row. No test runs until the owner's sequencing decision lands; the names are the contract the implementation must keep.

## Proof levels

| Level | Harness |
|---|---|
| L1 Unit | A `#[cfg(test)]` module, a crate test or a Python unit test |
| L3 Served | The served harness or a served Python test through the production dispatch |

## Per-row proof map

One row per leaf requirement. A planned test names the exact path that the row adds.

| ID | Test | Level | Required observation |
|---|---|---|---|
| `MEDULLA-VERIFICATION-ARTIFACTS-R001` | `tests/verification_artifacts/test_audit_artifact_ingest.py::test_declared_output_format_becomes_typed_nodes` (planned; design-gated) | L3 | A fixture artifact set ingests; typed nodes read back by digest; an identical re-ingest writes nothing new; a malformed artifact refuses with a stable code and half-ingests nothing. |
| `MEDULLA-VERIFICATION-ARTIFACTS-R002` | `tests/verification_artifacts/test_tcb_audit_entries.py::test_failing_entry_never_becomes_a_proof` (planned; design-gated) | L3 | A passing and a failing/sorry-bearing audit entry both store as-is with run provenance; the failing entry's standing stays unproven. |
| `MEDULLA-VERIFICATION-ARTIFACTS-R003` | `tests/verification_artifacts/test_request_bindings.py::test_bindings_connect_run_to_code_graph` (planned; design-gated) | L3 | Every binding resolves to a graph node or records the unresolved-binding marker; no code fact changes. |
| `MEDULLA-VERIFICATION-ARTIFACTS-R004` | `tests/verification_artifacts/test_cross_language_mapping.py::test_theorem_covers_function_and_assumptions_answer` (planned; design-gated) | L3 | The coverage, assumptions and derivation-chain questions answer through served reads; an unmapped symbol answers no-mapping-held. |
| `MEDULLA-VERIFICATION-ARTIFACTS-R005` | `tests/verification_artifacts/test_gate_discipline.py::test_empty_artifact_universe_refuses` (planned; design-gated) | L1 | An empty artifact universe refuses (the `tools/xtask/src/mint_lease_call_sites.rs` shape); a known-bad fixture asserts the stable refusal code. |

## Gate discipline

Every bound test carries a known-bad half: a malformed or failing artifact must refuse with a stable code, never a silent skip. Every scan gate refuses an empty universe — a gate that would report coverage it does not have on zero artifacts fails. No baseline files and no `--update-baseline` flag; the reviewed-ledger shape of `tools/xtask/src/integration_baseline.rs` (owner and review-by per entry; fails when something new joins and when something on the list starts passing) is the only permitted exception shape.

## Failure modes

- An artifact path that silently falls back to plain-text ingestion instead of the declared extractor: fails `R001`'s refusal observation.
- An audit entry that upgrades a claim standing: fails `R002` and the `MEDULLA-LEAN-JUSTIFICATION-R007` seam.
- A mapping inferred from name similarity: fails `R004`'s declared-data rule.
- A gate that passes on an empty universe: fails `R005`.
