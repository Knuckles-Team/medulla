# MEDULLA-BUSINESS-OPS — Data model

Governing spec: [spec.md](spec.md). Rows: [requirements.md](requirements.md).

The pack lives in `crates/medulla-core/ontology/business_ops-v1.ttl` and its shapes in `crates/medulla-core/ontology/business_ops-v1.shapes.ttl`. Every class rolls up to a class of the core foundation (MEDULLA-BUSINESS-OPS-R001.8).

## Classes

| Class | Parent | Row |
|---|---|---|
| `:BusinessProfile` | `:LegalEntity` | MEDULLA-BUSINESS-OPS-R001.1 |
| `:Brand` | `:DomainEntity` | MEDULLA-BUSINESS-OPS-R001.1 |
| `:RoleAssignment` | `:DomainEntity` | MEDULLA-BUSINESS-OPS-R001.1 |
| `:ApprovalRule` | `:GovernanceRule` | MEDULLA-BUSINESS-OPS-R001.1 |
| `:ClaimPolicy` | `:Policy` | MEDULLA-BUSINESS-OPS-R001.1 |
| `:ApprovedPhrase` | `:DomainEntity` | MEDULLA-BUSINESS-OPS-R001.1 |
| `:ForbiddenPhrase` | `:DomainEntity` | MEDULLA-BUSINESS-OPS-R001.1 |
| `:Product` | `:SupplyChainItem` | MEDULLA-BUSINESS-OPS-R001.2 |
| `:ProductVariant` | `:Product` | MEDULLA-BUSINESS-OPS-R001.2 |
| `:ProductionBatch` | `:SupplyChainItem` | MEDULLA-BUSINESS-OPS-R001.2 |
| `:InventoryLot` | `:SupplyChainItem` | MEDULLA-BUSINESS-OPS-R001.2 |
| `:OrderLine` | `:DomainEntity` | MEDULLA-BUSINESS-OPS-R001.3 |
| `:Payment` | `:DomainEntity` | MEDULLA-BUSINESS-OPS-R001.3 |
| `:Refund` | `:DomainEntity` | MEDULLA-BUSINESS-OPS-R001.3 |
| `:Payout` | `:DomainEntity` | MEDULLA-BUSINESS-OPS-R001.3 |
| `:Fee` | `:DomainEntity` | MEDULLA-BUSINESS-OPS-R001.3 |
| `:PurchaseOrderLine` | `:DomainEntity` | MEDULLA-BUSINESS-OPS-R001.4 |
| `:GoodsReceipt` | `:DomainEntity` | MEDULLA-BUSINESS-OPS-R001.4 |
| `:StockLevel` | `:DomainEntity` | MEDULLA-BUSINESS-OPS-R001.4 |
| `:ReorderPolicy` | `:RuleSpec` | MEDULLA-BUSINESS-OPS-R001.4 |
| `:Jurisdiction` | `:DomainEntity` | MEDULLA-BUSINESS-OPS-R001.5 |
| `:ComplianceObligation` | `:GovernanceRule` | MEDULLA-BUSINESS-OPS-R001.5 |
| `:RecurrenceRule` | `:RuleSpec` | MEDULLA-BUSINESS-OPS-R001.5 |
| `:HolidayCalendar` | `:DomainEntity` | MEDULLA-BUSINESS-OPS-R001.5 |
| `:ObligationInstance` | `:DomainEntity` | MEDULLA-BUSINESS-OPS-R001.5 |
| `:EvidenceItem` | `:Evidence` | MEDULLA-BUSINESS-OPS-R001.5 |
| `:TaxRegistration` | `:DomainEntity` | MEDULLA-BUSINESS-OPS-R001.6 |
| `:TaxRate` | `:DomainEntity` | MEDULLA-BUSINESS-OPS-R001.6 |
| `:TaxReturn` | `:ObligationInstance` | MEDULLA-BUSINESS-OPS-R001.6 |
| `:ApprovalRequest` | `:DomainEntity` | MEDULLA-BUSINESS-OPS-R001.7 |
| `:GateDecision` | `:Decision` | MEDULLA-BUSINESS-OPS-R001.7 |
| `:DeployRecord` | `:DomainEntity` | MEDULLA-BUSINESS-OPS-R001.7 |
| `:RuleSpec` | `:GovernanceRule` | MEDULLA-BUSINESS-OPS-R002.1 |

## Traceability properties (MEDULLA-BUSINESS-OPS-R001.2)

| Property | Domain | Range |
|---|---|---|
| `:variantOfProduct` | `:ProductVariant` | `:Product` |
| `:batchOfVariant` | `:ProductionBatch` | `:ProductVariant` |
| `:lotOfBatch` | `:InventoryLot` | `:ProductionBatch` |
| `:madeFromLot` | `:ProductionBatch` | `:InventoryLot` |
| `:lotSupplier` | `:InventoryLot` | `:Supplier` |
| `:lotQuantityUnit` | `:InventoryLot` | `xsd:string` |
| `:lotStatus` | `:InventoryLot` | `xsd:string` |

The lot quantity reuses `:lotQuantity` of `finance-v1.ttl`. The pack declares it nowhere.

## Shapes

`business_ops-v1.shapes.ttl` holds these node shapes: `BusinessProfileShape`, `ApprovalRuleShape`, `MoneyShape`, `OrderLineMoneyShape`, `RefundShape`, `ObligationInstanceShape`, `RecurrenceRuleShape`, `TaxRegistrationShape`, `RawTaxIdentifierShape`, `TaxRateShape`, `TaxReturnShape`, `ApprovalRequestShape`, `GateDecisionShape`, `DeployRecordShape`, `IncidentSeverityShape`, `IncidentOpeningShape`, `RuleSpecShape` and `InventoryLotShape`.

## Status machines

- `ObligationInstanceMachine` in `crates/medulla-core-lifecycle/src/obligation_machine.rs`, mirrored in `state-machines-v1.ttl`. Its `apply` is the only writer of an instance status (MEDULLA-BUSINESS-OPS-R001.5).
- `ApprovalRequestMachine` in `crates/medulla-core-vocabulary/src/approval_machine.rs`, mirrored in `state-machines-v1.ttl`. Its `apply` is the only writer of a request status (MEDULLA-BUSINESS-OPS-R001.7).
