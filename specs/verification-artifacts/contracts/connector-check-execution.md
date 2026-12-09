# Seam: the connector owns check execution and this family ingests its outputs

Provider: medulla MEDULLA-VERIFICATION-ARTIFACTS-R001
Consumer: scion-sdk CONN-LEAN-MCP-R001

The engine never spawns a verification toolchain (`MEDULLA-LEAN-JUSTIFICATION-R001`): the connector runs the checker and returns the run's structured outputs — obligations, audit-log entries and request bindings — as ingested bytes. This family stores those artifacts as typed graph nodes and edges; it never re-runs a check and never upgrades a failing artifact into a proof (`MEDULLA-LEAN-JUSTIFICATION-R007`).

## Wire shape

The artifact bytes arrive through the existing ingest surfaces under the `Method::SourceIngest` batch discipline; one declared structural extractor per output format turns the bytes into typed nodes keyed by the run's digests. The output format is a declared integration surface; a new format is a new declared extractor row, never a silent fallback. The exact wire shape is named at implementation planning behind the family's design gate.

## Refusal codes

An unsupported output format refuses with a stable code (planned; named at implementation). A malformed artifact refuses with a stable code and the batch half-ingests nothing. A failing or `sorry`-bearing audit entry ingests as-is — a refusal never launders a standing.

## Authoritative types

- `crates/medulla-types/src/contract/server_error_code.rs` (existing: refusal codes register here)
- Artifact node and edge types: planned; declared at implementation planning behind the design gate. Receipt and standing types stay with `MEDULLA-LEAN-JUSTIFICATION-R005` and `MEDULLA-LEAN-JUSTIFICATION-R007`.

## Test vectors

- `tests/verification_artifacts/test_audit_artifact_ingest.py` (planned; design-gated)
- `tests/verification_artifacts/test_tcb_audit_entries.py` (planned; design-gated)

## Owner rows

- medulla: MEDULLA-VERIFICATION-ARTIFACTS-R001 (artifact ingest) and MEDULLA-VERIFICATION-ARTIFACTS-R002 (TCB audit entries).
- scion-sdk: CONN-LEAN-MCP-R001 (check execution and receipts).
