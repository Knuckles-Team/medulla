# Seam: tenant-scoped WorkItems on the control graph

Provider: medulla MEDULLA-IDENTITY-R763
Consumer: arbora ARBORA-OPS-R021.4.5.1.2

## Wire shape

Arbora calls `ListWorkItems`, `GetWorkItem`, `CancelWorkItem`, `SubmitWorkItem` and `SubmitWorkItems` on the `__control__` graph under the caller's own verified session (a principal holding a tenant role). Medulla admits the call and scopes it per row to items whose `tenant_id` is the caller's verified tenant: a list page holds only those items and its cursor never crosses into another tenant's rows. The request and result shapes are unchanged.

## Refusal codes

`ACCESS_DENIED` for a get, cancel or submit that touches another tenant's item or names another tenant; nothing changes and the detail does not name the other tenant.

## Authoritative types

The WorkItem methods in `crates/medulla-protocol-types/src/protocol/method/` and their result contracts in `crates/medulla-protocol-types-result-contract/src/result_contract/coordination.rs`; the store reads and writes in `crates/medulla-work-store/src/redb_store/work_item/`.

## Test vectors

The served vector is named by the test cell of `MEDULLA-IDENTITY-R763` in `test-spec.md`.
