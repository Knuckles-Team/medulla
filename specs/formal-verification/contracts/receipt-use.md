# Seam: the proof receipt as the merge-law row uses it

Provider: lean-mcp CONN-LEAN-MCP-R001
Consumer: medulla MEDULLA-FORMAL-VERIFICATION-R001.12

## Wire shape

The wire shape is the receipt of `../../lean-justification-engine/contracts/lean-check-receipt-seam.md`. The row reads `declaration`, `statement_digest`, `toolchain_version` and the verdict. It reads nothing else.

## Refusal codes

The codes of the receipt seam apply unchanged. A failing receipt leaves the claim without proof.

## Authoritative types

`ProofReceipt` at `crates/medulla-types/src/proof.rs:92` is authoritative on the engine side. The connector owns the fields.

## Test vectors

`tests/formal/vectors/merge_laws_receipt.json` (planned) holds one passing receipt and one with a changed statement digest.
