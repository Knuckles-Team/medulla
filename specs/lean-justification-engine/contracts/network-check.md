# Seam: the network check through the arbora door

Provider: lean-mcp CONN-LEAN-MCP-R033
Consumer: medulla MEDULLA-LEAN-JUSTIFICATION-R011.1
Consumer: medulla MEDULLA-LEAN-JUSTIFICATION-R011.2

## Wire shape

The engine posts the `lean_check_network` call as JSON through the same door endpoint as `lean_check`: the canonical network description and its `description_digest`. It also sends the device profile reference (the supported operators and number format only) and the claim kinds requested. The connector answers with `description_digest`, `toolchain_version`, `checker_id` and a `claims` list. Each claim has `kind` (`shape_sound`, `parameter_count`, `memory_bytes`, `operator_supported`, `output_bound`, `roundoff_bound` or `export_matches`), `level` (`proved`, `checked`, `tested`, `assumed` or `trusted`), `value`, `assumptions`, `detail` and, for a proved claim, a seven-field receipt. A claim the connector cannot state is absent and listed under `not_stated` with a reason.

## Refusal codes

`TOOLCHAIN_MISMATCH`, `TOOLCHAIN_MISSING`, `CHECK_TIMEOUT` map as in `lean-check-receipt-seam.md`. `OPERATOR_UNSUPPORTED` eliminates the candidate on the checker side (MEDULLA-NETWORK-DESIGN-R004.3). `DESCRIPTION_INVALID` is a claim-level refusal that the engine records as unchecked.

## Authoritative types

The claim fields are authoritative in lean-mcp (`lean_mcp/network_check.py`, planned). The engine type is `NetworkCheckResult` at `crates/medulla-types/src/proof.rs` (planned).

## Test vectors

`tests/test_network_check.py` in lean-mcp (planned) and `crates/medulla-prover/src/network_adapter.rs::tests` (planned) load the same JSON vectors. They hold a full response, a response with an assumed claim and a proved claim with a failing receipt.
