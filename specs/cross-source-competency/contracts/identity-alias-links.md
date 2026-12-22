# Seam: identity-alias-links (SCION-SOURCE-INGEST-R926.13)

Provider: scion-sdk SCION-SOURCE-INGEST-R926.13
Consumer: medulla MEDULLA-CQ-XSRC-R048

## Wire shape

The connector pair emits one normalized key per record under the contract
`identity-alias-links` (key `person`); the engine's link-keys module attaches each key as
a `core:LinkKey` node (`linkkey:identity-alias-links:<key>`) through the same ontology path
as `identity-links-v1.ttl`, and the derived property
`aliasOf` chains over `hasAliasKey`, the relationship both peers emit, and its
inverse `aliasKeyRecord`, so the two peer records are reachable from each other. The derivation
reads one snapshot and writes nothing; an unconnected side abstains.

## Refusal codes

A side without a key node abstains with `Unconnected`
(MEDULLA-SRC-AUTH-R006); a key node that fails the module shape refuses at
import (MEDULLA-CQ-XSRC-R013).

## Authoritative types

The link contract and the key normalizers: scion-sdk
`SCION-SOURCE-INGEST-R926.13`. The module and the chain:
`crates/medulla-core/ontology/link-keys-v1.ttl` and
`link-keys-v1.shapes.ttl` (planned); the row: `MEDULLA-CQ-XSRC-R048`.

## Test vectors

`crates/medulla-rdf/tests/link_keys_identity_alias.rs::identity_alias_chain_joins_both_sides` (planned) holds the fixture pair: one connected pair and one
unconnected side.
