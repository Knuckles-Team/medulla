# MEDULLA-BUSINESS-OPS — Data model

This spec adds vocabulary to one core ontology module, `core:business_ops@1`, and its shapes. Terms live in `crates/medulla-core/ontology/business_ops-v1.ttl` under the core namespace `https://knuckles-team.github.io/ontology/core#` (prefix `:`). Shapes live in `crates/medulla-core/ontology/business_ops-v1.shapes.ttl`. The module is static vocabulary composed at server bootstrap. It adds no table, no served method and no Rust type.

## Entities

### Product, variant, batch and lot traceability (MEDULLA-BUSINESS-OPS-R001.2)

- Classes: `:Product` (subclass of `:SupplyChainItem`), `:ProductVariant` (subclass of `:Product`), `:ProductionBatch` (subclass of `:SupplyChainItem`) and `:InventoryLot` (subclass of `:SupplyChainItem`).
- Object properties: `:variantOfProduct` (`:ProductVariant` to `:Product`), `:batchOfVariant` (`:ProductionBatch` to `:ProductVariant`), `:lotOfBatch` (`:InventoryLot` to `:ProductionBatch`), `:madeFromLot` (`:ProductionBatch` to `:InventoryLot`, an input lot the batch consumed) and `:lotSupplier` (`:InventoryLot` to `:Supplier`).
- Datatype properties: `:lotQuantityUnit` (`xsd:string`, a unit code) and `:lotStatus` (`xsd:string`). The lot quantity reuses `:lotQuantity` of `finance-v1.ttl` (`xsd:decimal`); this module does not redeclare it.
- Ranges gained by existing properties: `:lineLot` ranges over `:InventoryLot`; `:lineVariant`, `:stockVariant`, `:purchaseLineVariant` and `:reorderVariant` range over `:ProductVariant`.
- Reused, never redeclared: `:Lot` (finance), `:suppliedBy` (technology reference model), `:variantOf` (harness).

## Shapes

- `kg:InventoryLotShape` targets `kg:InventoryLot`: exactly one `kg:lotOfBatch` of class `kg:ProductionBatch`, exactly one `kg:lotQuantity` of `xsd:decimal`, exactly one `kg:lotQuantityUnit` of `xsd:string`, and at most one `kg:lotStatus` in `open`, `released`, `quarantined`, `recalled`, `exhausted`.

## State

`:lotStatus` is the status the source system reports, copied by ingest. No engine writer moves it, so it is data, not a lifecycle. It carries no state machine. The shape bounds the value set.

## Traversals

- Orders holding lot L: the `:OrderLine` nodes whose `:lineLot` is L or a lot downstream of L. A lot is downstream when its batch's `:madeFromLot` closure reaches L. `:lineOfOrder` leads from each line to its order.
- Lots that fed batch B: the transitive closure of `:madeFromLot` from B through `:lotOfBatch`.
