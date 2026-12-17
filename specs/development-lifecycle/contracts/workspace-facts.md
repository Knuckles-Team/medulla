# Seam: workspace facts from the workspace connector

Governing spec: [spec.md](../spec.md).

Provider: medulla MEDULLA-SDLC-R040
Provider: medulla MEDULLA-SDLC-R040.1
Provider: medulla MEDULLA-SDLC-R040.2
Consumer: workspace-connector CONN-WORKSPACE-CONNECTOR-HOST-R005.1
Consumer: workspace-connector CONN-WORKSPACE-CONNECTOR-HOST-R009.2

## Wire shape

The connector sends fact batches through `Method::SourceIngest`. A batch holds at most 500 facts. Each fact is one state snapshot of one workspace. The connector sends each change as its own fact, in order.

| Field | Meaning |
|---|---|
| `id` | The stable id of one workspace |
| `repository`, `branch` | The repository and branch of the checkout |
| `location` | `local`, `remote`, `container` or `cloud` |
| `principal` | The principal the workspace belongs to |
| `state` | One of Provisioning, Ready, Suspended, Failed or Stopped |
| `trust` | `Untrusted` or `Trusted` |
| `updated_at` | The UTC time of the change; display only |
| `rev` | The host revision of the workspace record; the engine orders facts by it and ignores a fact at or below the stored value |

The engine derives the one event between the stored and the reported state, and creates the record from the first fact. The fact holds no path, content or secret reference. The host machine node comes from the batch source.

## Refusal codes

- `WORKSPACE_STATE_ILLEGAL`: no edge joins the stored state and the reported state.
- `WORKSPACE_NOT_FOUND`: the workspace is absent or belongs to another tenant.
- `INGEST_TENANT_MISMATCH` and `INGEST_JOB_INVALID`: the batch breaks the tenant rule or the contract.

## Authoritative types

- `Workspace`, `WorkspaceState` and `WorkspaceTrust` in `crates/medulla-source-types/src/lifecycle.rs` (planned).
- `WorkspaceMachine` in `crates/medulla-source-types/src/workspace_machine.rs` (planned).

## Test vectors

- `tests/sdlc/test_workspace_records_served.py::test_fact_batch_is_ordered_idempotent_and_traceable` holds the batch vector.
- `crates/medulla-source-types/src/workspace_machine.rs::tests::every_legal_transition_applies_and_every_illegal_pair_refuses` holds the machine vector.
