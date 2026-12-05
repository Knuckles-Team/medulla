# Seam: the connector SDK sends a pack as pages

Provider: medulla MEDULLA-TYPED-PACKS-R023.1
Consumer: scion SCION-CENTRALIZED-CAPABILITIES-R029

## Wire shape

The sender splits a pack's entries into pages of at most 1024 entries, chains each page to the digest of the one before it, and sends one import request whose index carries the pages in order. A section over its per-chunk bound is sent as ordered chunks (MEDULLA-TYPED-PACKS-R023.2): each chunk carries its own digest and the section digest is the framed digest of the chunk digests.

## Refusal codes

`MALFORMED_INDEX`, `PACK_TOO_LARGE` and `PACK_DIGEST_MISMATCH`, as named by the rows. A refused import leaves the catalog unchanged.

## Authoritative types

`ConnectorPackIndex`, `PackEntryPage`, `PackSection` and `PackChunk` in `crates/medulla-catalog-types/src/connector_pack/`, and the Python wire models in `medulla/generated/connector_pack.py`.

## Test vectors

`crates/medulla-types/tests/fixtures/connector_pack_digest_vectors.json` and `tests/test_connector_pack_paged.py`.
