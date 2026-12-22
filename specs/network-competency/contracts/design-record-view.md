# Seam: the design record read by a person

Provider: medulla MEDULLA-CQ-NETWORK-R001.1
Provider: medulla MEDULLA-CQ-NETWORK-R001.2
Provider: medulla MEDULLA-CQ-NETWORK-R001.3
Consumer: arbora ARBORA-OPS-R943
Consumer: overstory OVERSTORY-DECIDE-R013.1
Consumer: overstory OVERSTORY-DECIDE-R013.2
Consumer: overstory OVERSTORY-DECIDE-R013.3

## Wire shape

The view calls the served questions of MEDULLA-CQ-NETWORK-R001.1 to R001.3 through arbora. For one design record it receives these parts.

- The record identifier and state.
- The chosen candidate digest, layers and number format.
- The trained export digest, the weights digest and the `export_matches` result.
- The device profile digest and the basis of each used fact.
- Each dropped candidate with its `Elimination` list.
- Each claim with `kind`, `basis`, `phrase`, `receipt_id`, `checker_id`, `toolchain_version`, `check_level` (`receipt_only` or `independently_checked`) and `assumptions`.
- Each measurement with metric, value, unit, sample count and device digest.

A write comes only as an approval through arbora (ARBORA-OPS-R943).

## Refusal codes

`DESIGN_RECORD_NOT_FOUND` (no record for the machine), `NETWORK_SCOPE_DENIED` (the caller lacks `reasoning:run`), `NO_CANDIDATE_FITS` (the record is Refused. The response carries the excluding limits, so the view shows them and not an error).

## Authoritative types

The response types are `crates/medulla-query-types/src/network_wire.rs` (planned). The phrase table is `crates/medulla-network/src/phrases.rs` (planned). The view prints the `phrase` field and holds no table of its own.

## Test vectors

`tests/network/test_network_cq_served.py` runs the three questions over a Ranked, a Final and a Refused record. The overstory tests replay those responses as fixtures under `src/test/fixtures/network/` (planned).
