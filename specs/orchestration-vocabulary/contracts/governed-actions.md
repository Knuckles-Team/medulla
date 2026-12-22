# Seam: governed actions

Provider: medulla MEDULLA-ORCH-VOCAB-R821
Provider: medulla MEDULLA-ORCH-VOCAB-R821.3
Provider: medulla MEDULLA-ORCH-VOCAB-R821.4
Provider: medulla MEDULLA-ORCH-VOCAB-R821.5
Provider: medulla MEDULLA-ORCH-VOCAB-R821.6
Provider: medulla MEDULLA-ORCH-VOCAB-R821.13
Provider: medulla MEDULLA-ORCH-VOCAB-R821.17
Provider: medulla MEDULLA-ORCH-VOCAB-R821.18
Provider: medulla MEDULLA-ORCH-VOCAB-R821.19
Provider: medulla MEDULLA-UNIFIED-DATA-PLANE-R766.3
Provider: medulla MEDULLA-UNIFIED-DATA-PLANE-R766.2
Consumer: arbora ARBORA-OPS-R945
Consumer: arbora ARBORA-OPS-R945.1
Consumer: arbora ARBORA-OPS-R945.5
Consumer: arbora ARBORA-OPS-R945.6
Consumer: arbora ARBORA-OPS-R941.1
Consumer: arbora ARBORA-OPS-R945.2
Consumer: arbora ARBORA-OPS-R901
Consumer: arbora ARBORA-OPS-R918.12
Consumer: arbora ARBORA-FLEET-R135.2
Consumer: scion-sdk SCION-CONNECTOR-CONTROL-R944
Consumer: scion-sdk SCION-CONNECTOR-CONTROL-R955
Consumer: scion-sdk SCION-CONNECTOR-CONTROL-R958
Consumer: scion-sdk SCION-CONNECTOR-CONTROL-R958.1

## Wire shape

A caller sends one of three methods. `GovernedActionPropose{tenant, kind, params, idempotency_key}` creates an action in `Proposed` or answers the stored action with the same `(tenant, kind, bound_digest)`. A propose may also carry `min_approvals` (1 to 5) and `pending_ttl_s`; they make the action stricter than its kind and never looser. While too few people can approve a waiting action, its answer carries `approver_gap: {needed, possible, groups, until_ms?}`. `GovernedActionTransition{action_id, event, evidence}` applies one event of `preview`, `approve`, `deny`, `withdraw`, `expire`, `begin`, `finish_ok`, `finish_err` or `revoke`. `GovernedActionRead{read}` answers `Action`, `List`, `Kind` or `MachineTable`. Every answer carries the record: `action_id`, `kind`, `state`, `bound_digest`, `approvals`, `expires_at`, `revision` and the audit events (`GovernedActionAuditEvent`) in sequence order. A refused edge answers the four fields of `TransitionRefused` and no state change. `MachineTable` answers the ten states, nine events, fourteen edges (ids `G01` to `G14`) and the ten guard names; the host generates its mirror from it. A connector library proposes and reads only, and holds no mirror.

The built-in kind `review` has the params `{repository, revision, title, row_id?, test_id?}` and the result `review:<revision>`. It has no effect outside its own record.

## Refusal codes

`TRANSITION_REFUSED`, `GOVERNED_KIND_UNKNOWN`, `GOVERNED_KIND_INVALID`, `GOVERNED_PARAMS_INVALID`, `GOVERNED_ACTION_NOT_FOUND`, `GOVERNED_SELF_APPROVAL`, `GOVERNED_APPROVER_NOT_AUTHORIZED`, `GOVERNED_DUPLICATE_APPROVER`, `GOVERNED_DIGEST_MISMATCH`, `GOVERNED_ALREADY_SPENT`, `GOVERNED_EXPIRED`, `GOVERNED_EXECUTOR_NOT_PROCESS`, `GOVERNED_REFERENCE_INVALID`, `GOVERNED_AUDIT_UNAVAILABLE`, `TENANT_SCOPE_REQUIRED`, `INVALID_ARGUMENT`. The typed code of a false guard atom is chosen by the fixed order of `data-model.md`, "Typed code of the first false atom". `GOVERNED_ALREADY_SPENT` is answered for any `begin` on an action whose `begun_at_ms` is set. Map from the codes this family replaces: `SELF_APPROVAL`, `approval_self_approved` and `ELEVATION_SELF_APPROVAL` to `GOVERNED_SELF_APPROVAL`; `PLAN_CONSUMED` and `approval_spent` to `GOVERNED_ALREADY_SPENT`; `PLAN_EXPIRED`, `APPROVAL_EXPIRED` and `approval_expired` to `GOVERNED_EXPIRED`; `PLAN_MISMATCH` and `approval_unbound` to `GOVERNED_DIGEST_MISMATCH`; `ELEVATION_NOT_APPROVER` to `GOVERNED_APPROVER_NOT_AUTHORIZED`; the other elevation codes map as in `MEDULLA-ORCH-VOCAB-R821.11`.

## Authoritative types

`GovernedActionState`, `GovernedActionEvent`, `GovernedGuard`, `GovernedActionKindDecl`, `GovernedActionAuditEvent` and `GOVERNED_ACTION_MACHINE` in `crates/medulla-work-types/src/governed_action.rs` (planned). The method variants in `crates/medulla-protocol-types/src/protocol/method/` (planned).

## Test vectors

The served tests of `MEDULLA-ORCH-VOCAB-R821.4`, `MEDULLA-ORCH-VOCAB-R821.5` and `MEDULLA-ORCH-VOCAB-R821.6`, and the table vector file `conformance/governed-action-machine.json` (planned) that holds every legal edge and every illegal pair. Arbora runs the same file.
