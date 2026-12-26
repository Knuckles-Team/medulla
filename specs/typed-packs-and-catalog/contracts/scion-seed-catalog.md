# Seam: instance data ships as the seed catalog

Provider: scion-sdk SCION-CONNECTOR-CONTROL-R936
Provider: craft-suite-api CONN-CRAFT-SUITE-API-CONNECTOR-CONTENT-R013
Consumer: medulla MEDULLA-TYPED-PACKS-R823
Consumer: medulla MEDULLA-TYPED-PACKS-R823.6

## Wire shape

A connector pack holds its vocabulary in `ontology` and `shapes` entries and every typed individual in the entry `seed://catalog` (kind `seed_part`, media type `text/turtle`), with `seed://identity` and `seed://references` for the other two parts. The SDK serves each non-empty part at `seed://<connector>/<part>.ttl` and the pack builder captures it under the part's own URI. A pack property that the catalog part uses is annotated `seed:admittedPart "catalog"` in the vocabulary, so the engine admits it in that part only (`MEDULLA-TYPED-PACKS-R823.2`). The surface contracts of `SCION-CONNECTOR-CONTROL-R916` travel in the catalog part; no pack serves `ontology://<connector>/contracts.ttl`. Readers find the contracts at one place, the default graph of the served SPARQL read, for a pack in either form (`SCION-CONNECTOR-CONTROL-R936`, `MEDULLA-TYPED-PACKS-R823.6`).

## Refusal codes

`ATTACH_PACK_SCHEMA_INSTANCE_DATA` for a schema member that holds an individual, and `SCHEMA_SOURCES_TOO_LARGE` for delivered members over the bound of `MEDULLA-TYPED-PACKS-R061.1`, from the engine at import and at attach and from the SDK at pack build. `SEED_BULK_DATA` for a seed triple that uses a pack predicate outside its admitted part. The engine and the SDK use the one rule of `MEDULLA-TYPED-PACKS-R823.1`; a test in each repository compares the engine declaration list.

## Authoritative types

`first_schema_individual` in `crates/medulla-handler-admin-schema/src/admin/connector_pack/schema_individuals.rs` and `scion_sdk/artifacts/schema_individuals.py`.

## Test vectors

`crates/medulla-handler-admin-schema/src/admin/connector_pack/schema_individuals.rs::tests::the_individual_rule_matches_its_table` and `tests/test_schema_individuals.py::test_the_rule_matches_the_engine_table` run the same table of cases.
