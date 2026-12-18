# Seam: the network check as the design engine uses it

Provider: medulla MEDULLA-NETWORK-DESIGN-R001.5
Consumer: medulla MEDULLA-NETWORK-DESIGN-R001.5
Consumer: medulla MEDULLA-NETWORK-DESIGN-R004.1
Consumer: medulla MEDULLA-NETWORK-DESIGN-R004.3

## Wire shape

The wire shape is the one of `../../lean-justification-engine/contracts/network-check.md`. The design engine reads two things from it. It reads the operator list that the check supports, once per request, to eliminate candidates. It reads the claim list of a check to record each claim with its level.

## Refusal codes

`TOOLCHAIN_MISSING` and `CHECK_TIMEOUT` leave the claim open with the code (R004.1). `OPERATOR_UNSUPPORTED` eliminates the candidate on the checker side (R004.3).

## Authoritative types

The claim fields are authoritative in lean-mcp. The design record stores them unchanged.

## Test vectors

`crates/medulla-network/tests/vectors/network_check_*.json` (planned) reuse the vectors of the lean-mcp contract `contracts/network-check.md`.
