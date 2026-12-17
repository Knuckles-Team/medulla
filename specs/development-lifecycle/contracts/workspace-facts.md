# Seam: workspace facts from the workspace connector

Governing spec: [spec.md](../spec.md).

Provider: medulla MEDULLA-SDLC-R040
Provider: medulla MEDULLA-SDLC-R040.1
Provider: medulla MEDULLA-SDLC-R040.2
Consumer: workspace-connector CONN-WORKSPACE-CONNECTOR-HOST-R005.1

## Wire shape

The connector sends fact batches through `Method::SourceIngest`. A batch holds at most 500 events.

| Field | Meaning |
|---|---|
| `workspace_id` | The stable id of one workspace |
| `seq` | The connector sequence number; the engine ignores a value at or below the stored one |
| `event` | One event of the `workspace` machine, or `TrustGranted`, `TrustRevoked` or `HostChanged` for the trust machine |
| `repo`, `branch` | The repository and branch of the checkout |
| `location_kind`, `location_machine` | `local`, `remote`, `container` or `cloud`, and the host machine node |
| `principal` | The principal the workspace belongs to |

The workspace states are Provisioning, Ready, Suspended, Failed and Stopped. The trust states are Untrusted and Trusted.

## Refusal codes

- `WORKSPACE_STATE_ILLEGAL`: the event is not legal in the stored state.
- `WORKSPACE_NOT_FOUND`: the workspace is absent or belongs to another tenant.
- `INGEST_TENANT_MISMATCH` and `INGEST_JOB_INVALID`: the batch breaks the tenant rule or the contract.

## Authoritative types

- `Workspace`, `WorkspaceState` and `WorkspaceTrust` in `crates/medulla-source-types/src/lifecycle.rs` (planned).
- `WorkspaceMachine` in `crates/medulla-source-types/src/workspace_machine.rs` (planned).

## Test vectors

- `tests/sdlc/test_workspace_records_served.py::test_fact_batch_is_ordered_idempotent_and_traceable` holds the batch vector.
- `crates/medulla-source-types/src/workspace_machine.rs::tests::every_legal_transition_applies_and_every_illegal_pair_refuses` holds the machine vector.
