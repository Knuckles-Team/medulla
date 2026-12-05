# Seam: a connector pack with no entry cap arrives as pages

Provider: medulla MEDULLA-TYPED-PACKS-R023.1
Consumer: arbora ARBORA-FLEET-R041

## Wire shape

The pack index carries `pages`, an ordered list of `PackEntryPage`. A page holds `position` (zero-based), `previous_page_digest` (the zero digest for the first page, otherwise the digest of the page before) and `entries` (at most 1024). The import commits one pack head after the last page validated. The retire request pages its URIs the same way (`uri_pages`) and the import record and retire result page their entries.

## Refusal codes

`MALFORMED_INDEX` for a missing, duplicate, reordered or digest-mismatched page. `PACK_TOO_LARGE` for one page past its decode bound. A refused import leaves the catalog unchanged.

## Authoritative types

`PackEntryPage`, `PackUriPage`, `PackEntryRecordPage`, `PackRetiredPage` and `MAX_PACK_PAGE_ENTRIES` in `crates/medulla-catalog-types/src/connector_pack/page.rs`. The page digest is the framed digest of the position, the previous page digest, the entry count and each entry digest.

## Test vectors

`crates/medulla-types/tests/fixtures/connector_pack_digest_vectors.json` carries a paged index whose chain a sender in another language computed; `tests/test_connector_pack_paged.py` holds the served vectors.
