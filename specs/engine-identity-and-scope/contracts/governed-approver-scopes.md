# Seam: approver scopes of the governed action kinds

Provider: medulla MEDULLA-IDENTITY-R773
Provider: medulla MEDULLA-IDENTITY-R774
Provider: medulla MEDULLA-IDENTITY-R775
Provider: medulla MEDULLA-IDENTITY-R776
Consumer: arbora ARBORA-FLEET-R135.1
Consumer: arbora ARBORA-FLEET-R136.1
Consumer: arbora ARBORA-OPS-R945.5
Consumer: arbora ARBORA-OPS-R945.2
Consumer: scion-sdk SCION-CONNECTOR-CONTROL-R955
Consumer: scion-sdk SCION-CONNECTOR-CONTROL-R956
Consumer: scion-sdk SCION-CONNECTOR-CONTROL-R957

## Wire shape

A kind declaration names its approver scopes in `approver_scopes`. The engine catalog holds each of these scopes, and one built-in group gives it. The approver is also a member of `governed-action-approvers`, which gives `governance:approve-action`:

| Scope | Built-in group |
|---|---|
| `connector:approve-destructive` | `connector-destructive-approvers` |
| `connector:approve-effect` | `connector-effect-approvers` |
| `connector:approve-payment` | `payment-approvers` |
| `playbook:approve-heal` | `heal-approvers` |
| `identity:approve-members` | `access-approvers` |
| `fleet:pack-approve` | `pack-approvers` |
| `release:approve` | `release-approvers` |
| `tenant:provision-approve` | `tenant-provision-approvers` |
| `work-kind:approve` | `kind-registrar` |

A member of an approver group changes with an action of the kind `identity.approver_members`, params `{group_id, principal_id, change}`. `ConfigOp::RecoveryNotice` answers the open notice `{audit_id, person, at_ms, wait_until_ms}` or nothing, and `ConfigOp::RecoveryNoticeDelivered{audit_id}` closes it. The first owner takes every approver group in one step. `ConfigOp::OwnerApproverOffer` answers `{state, groups: [{group_id, scopes}], list_digest}`. `ConfigOp::OwnerApproverChoice{choice, list_digest, reauth: {second_factor, age_s, evidence_digest}}` answers `{state, groups}`; `choice` is `accept` or `decline` and `state` is `unasked`, `accepted` or `declined`. The published scope list gains nine entries.

## Refusal codes

- `GOVERNED_APPROVER_NOT_AUTHORIZED`: the approver holds no approver scope of the kind.
- `IDENTITY_OWNER_CHOICE_ANSWERED`: the question was answered before.
- `IDENTITY_OWNER_NOT_SOLE`: the store holds another active person, or the caller is not a person acting for itself.
- `IDENTITY_OWNER_REAUTH_REQUIRED`: no second factor, or one older than 300 seconds.
- `IDENTITY_OWNER_LIST_CHANGED`: the list the person saw is not the present list.
- `IDENTITY_APPROVER_CHANGE_UNAPPROVED`: a member of an approver group changes only through an approved action of the kind `identity.approver_members`.
- `IDENTITY_RECOVERY_NOT_NEEDED`: `access-approvers` has an active member, so the offline recovery changes nothing.

## Authoritative types

- `SCOPES` and `APPROVER_GROUPS` in `crates/medulla-capabilities/src/scopes.rs`.
- `BUILTIN_GROUPS` and `BUILTIN_ROLES` in `crates/medulla-identity-core-types-store/src/store/modes.rs`.

## Test vectors

- `crates/medulla-server-api/tests/engine_scope_catalog.rs::each_governed_kind_approver_scope_has_one_group` (planned).
- `crates/medulla-server-api/tests/engine_scope_catalog.rs::a_person_holds_a_governed_approver_scope_only_through_its_group` (planned).
