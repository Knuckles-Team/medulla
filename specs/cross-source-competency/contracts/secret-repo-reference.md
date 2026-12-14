# Seam: secret-repo-reference (SCION-SOURCE-INGEST-R926.14)

Provider: scion-sdk SCION-SOURCE-INGEST-R926.14
Consumer: medulla MEDULLA-CQ-XSRC-R030

## Wire shape

The connector pair emits one normalized key per record under the contract
`secret-repo-reference` (key `repository`); the engine's link-keys module attaches each key as
a `core:LinkKey` node (`linkkey:secret-repo-reference:<key>`) through the same ontology path
as `identity-links-v1.ttl`, and the derived property
`securesRepository` chains over `hasLinkKey` and the reference relationship, so the
anchor and the reference record are reachable from each other. The derivation
reads one snapshot and writes nothing; an unconnected side abstains.

## Refusal codes

A side without a key node abstains with `Unconnected`
(MEDULLA-SRC-AUTH-R006); a key node that fails the module shape refuses at
import (MEDULLA-WORLD-VIEW-R005).

## Authoritative types

The link contract and the key normalizers: scion-sdk
`SCION-SOURCE-INGEST-R926.14`. The module and the chain:
`crates/medulla-core/ontology/link-keys-v1.ttl` and
`link-keys-v1.shapes.ttl` (planned); the row: `MEDULLA-CQ-XSRC-R030`.

## Test vectors

`crates/medulla-rdf/tests/link_keys_secret_repo.rs::secret_repo_chain_joins_both_sides` (planned) holds the fixture pair: one connected pair and one
unconnected side.
