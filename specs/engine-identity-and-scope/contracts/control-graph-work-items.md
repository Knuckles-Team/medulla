# Seam: tenant-scoped WorkItems on the control graph

Provider: medulla MEDULLA-IDENTITY-R763
Provider: medulla MEDULLA-IDENTITY-R763.3
Provider: medulla MEDULLA-IDENTITY-R763.4
Provider: medulla MEDULLA-IDENTITY-R763.5
Provider: medulla MEDULLA-IDENTITY-R763.6
Consumer: arbora ARBORA-OPS-R021.4.5.1.2
Consumer: arbora ARBORA-OPS-R021.4.5.1.2.1

## Wire shape

Arbora calls `ListWorkItems`, `GetWorkItem`, `CancelWorkItem`, `SubmitWorkItem` and `SubmitWorkItems` on the `__control__` graph under the caller's own verified session (a principal holding a tenant role). Medulla admits the call and scopes it per row to items whose `tenant_id` is the caller's verified tenant: a list page holds only those items and its cursor never crosses into another tenant's rows. The request and result shapes are unchanged.

Every submitted item records its verified submitter (MEDULLA-IDENTITY-R763.2). `GetWorkItem` and `ListWorkItems` take `include_submitter` and then return `submitter {principal, tenant}`; `ListWorkItems` takes `submitter` as a filter. `ClaimWorkItem` takes `expected_submitter` together with `work_item_id` and then returns `submitter` (MEDULLA-IDENTITY-R763.3). An engine that has these arguments lists `ClaimWorkItem.expected_submitter` in `Health.ops`; a client sends them only then.

A caller reads the items it submitted in full. Of any other item of its tenant it gets `work_item_id`, `kind`, `status`, `version` and `updated_at_ms`, with an empty `input_ref` and `metadata`; an item without a submitter is absent (MEDULLA-IDENTITY-R763.4). A caller with the System role, or with a grant of Read or Admin on `__control__` through a role that is no tenant role, reads all items of its verified tenant in full. For such a caller `include_lease_expiry` on `GetWorkItem` and `ListWorkItems` adds `lease_expires_at_ms` to an item in state `leased` or `running`, also after the lease has run out (MEDULLA-IDENTITY-R763.6). The submitter cancels its own items and a caller with Admin on `__control__` every item of its tenant; for anybody else the cancel answers `missing` (MEDULLA-IDENTITY-R763.5).

## Refusal codes

`ACCESS_DENIED` for a get, cancel or submit that touches another tenant's item or names another tenant; nothing changes and the detail does not name the other tenant.

`WORK_ITEM_SUBMITTER_MISMATCH` for a claim whose `expected_submitter` did not submit the item, also when the item is unknown; nothing is written. An item another worker holds is no refusal: the claim answers `claimed: false`. `INVALID_ARGUMENT` for a submit that names a submitter and a cancel that names a `canceller`. A submit whose `depends_on` names an item the caller may not read in full is refused as for an unknown item.

## Authoritative types

The WorkItem methods in `crates/medulla-protocol-types/src/protocol/method/` and their result contracts in `crates/medulla-protocol-types-result-contract/src/result_contract/coordination.rs`; the store reads and writes in `crates/medulla-work-store/src/redb_store/work_item/`.

## Test vectors

The served vector is named by the test cell of `MEDULLA-IDENTITY-R763` in `test-spec.md`.
