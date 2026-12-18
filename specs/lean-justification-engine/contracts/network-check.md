# Seam: the network check through the arbora door

Provider: medulla MEDULLA-LEAN-JUSTIFICATION-R011.1
Consumer: medulla MEDULLA-LEAN-JUSTIFICATION-R011.1
Consumer: medulla MEDULLA-LEAN-JUSTIFICATION-R011.2

## Wire shape

The engine never calls the connector. A caller (an agent or a workflow) reaches the connector through arbora's door and calls `lean_check_network` with the canonical network description, its `description_digest`, the device profile reference (the supported operators and number format only) and the claim kinds requested; the caller then hands the connector's answer, unchanged, to the engine as the text field `check_result_json` of the `checked` event of `Method::RecordNetworkEvent` (MEDULLA-NETWORK-DESIGN-R001.9). The connector answers with `description_digest`, `toolchain_version`, `checker_id` and a `claims` list. Each claim has `kind` (`shape_sound`, `parameter_count`, `memory_bytes`, `operator_supported`, `output_bound`, `roundoff_bound` or `export_matches`), `level` (`proved`, `checked`, `tested`, `assumed` or `trusted`), `value`, `assumptions`, `detail` and, for a proved claim, a seven-field receipt. A claim the connector cannot state is absent and listed under `not_stated` with a reason.

## Refusal codes

`TOOLCHAIN_MISMATCH`, `TOOLCHAIN_MISSING`, `CHECK_TIMEOUT` map as in `lean-check-receipt-seam.md`. `OPERATOR_UNSUPPORTED` eliminates the candidate on the checker side (MEDULLA-NETWORK-DESIGN-R004.3). `DESCRIPTION_INVALID` is a claim-level refusal that the engine records as unchecked.

## Authoritative types

The claim fields are authoritative in lean-mcp (`lean_mcp/network_check.py`, planned). The engine type is `NetworkCheckResult` at `crates/medulla-types/src/proof.rs` (planned).

## Test vectors

`tests/test_network_check.py` in lean-mcp (planned) and `crates/medulla-prover/src/network_check.rs::tests` (planned) load the same JSON vectors. They hold a full response, a response with an assumed claim and a proved claim with a failing receipt.
