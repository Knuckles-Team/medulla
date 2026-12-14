# Seam: code-data-link (SCION-SOURCE-INGEST-R926.9)

Provider: scion-sdk SCION-SOURCE-INGEST-R926.9
Consumer: medulla MEDULLA-CQ-XSRC-R025

## Wire shape

The connector pair emits one normalized key per record under the contract
`code-data-link` (key `table`); the engine's link-keys module attaches each key as
a `core:LinkKey` node (`linkkey:code-data-link:<key>`) through the same ontology path
as `identity-links-v1.ttl`, and the derived property
`readsData` chains over `hasLinkKey` and the reference relationship, so the
anchor and the reference record are reachable from each other. The derivation
reads one snapshot and writes nothing; an unconnected side abstains.

## Refusal codes

A side without a key node abstains with `Unconnected`
(MEDULLA-SRC-AUTH-R006); a key node that fails the module shape refuses at
import (MEDULLA-WORLD-VIEW-R005).

## Authoritative types

The link contract and the key normalizers: scion-sdk
`SCION-SOURCE-INGEST-R926.9`. The module and the chain:
`crates/medulla-core/ontology/link-keys-v1.ttl` and
`link-keys-v1.shapes.ttl` (planned); the row: `MEDULLA-CQ-XSRC-R025`.

## Test vectors

`crates/medulla-rdf/tests/link_keys_code_data.rs::code_data_chain_joins_both_sides` (planned) holds the fixture pair: one connected pair and one
unconnected side.
