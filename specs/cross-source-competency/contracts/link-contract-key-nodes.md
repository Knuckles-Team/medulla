# Seam: link contracts mint the shared key nodes

Provider: scion-sdk SCION-SOURCE-INGEST-R926
Provider: scion-sdk SCION-SOURCE-INGEST-R926.22
Consumer: medulla MEDULLA-CQ-XSRC-R031
Consumer: medulla MEDULLA-CQ-XSRC-R005.7

## Wire shape

A connector declares an edge that names a link contract, and the sync path mints the shared key node `linkkey:<contract>:<key>` (`SCION-SOURCE-INGEST-R926`). The engine declares the key vocabulary and the derived properties (`MEDULLA-CQ-XSRC-R013` to `R028`). The record side of the edge is the contract's own relationship:

| Contract | Emitted by both peers | Inverse | Derived property |
|---|---|---|---|
| `workload-inventory-link` | `hasHostKey` | `hostKeyRecord` | `sameHost` |
| `network-edge-link` | `hasHostnameKey` | `hostnameKeyRecord` | `sameHostname` |
| `media-library-link` | `hasMediaKey` | `mediaKeyRecord` | `sameMediaItem` |
| `robot-device-link` | `hasDeviceKey` | `deviceKeyRecord` | `sameDevice` |
| `identity-alias-links` | `hasAliasKey` | `aliasKeyRecord` | `aliasOf` |

Each is a sub-property of `hasLinkKey`, and each inverse of `linkKeyRecord`. The anchor side of every contract and both peers of `meal-nutrition-link` emit `hasLinkKey`; a reference side emits the contract's reference relationship.

The cross-source planner of `MEDULLA-CQ-XSRC-R005.7` plans a join only through such a shared key node or an approved edge; a source declares its join keys by the contract edges it emits and by nothing else.

## Refusal codes

`PLAN_SCOPE_UNVERIFIED` when a planned join crosses no shared key node and no approved edge. The contract's own refusal `LINK_KEY_INVALID` refuses one edge at the connector and is not repeated here.

## Authoritative types

The contract registry is the SDK's (`scion_sdk/links`); the engine carries its property census (`MEDULLA-CQ-XSRC-R028`).

## Test vectors

`crates/medulla-virtual-graph/src/source_selection.rs::tests::a_join_plans_only_through_a_shared_link_key_node` proves the planner; the SDK proves the key node in `tests/links/test_link_contracts_served.py::test_two_connectors_land_one_shared_key`.
