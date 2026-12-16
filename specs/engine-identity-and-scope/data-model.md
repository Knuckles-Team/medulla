# MEDULLA-IDENTITY — Data model

This spec adds identity, scope and metadata types to the engine. Types marked new do not exist yet; the owning row names their exact file.

## Entities

### Issuer trust entry

- Fields: `issuer`, `jwks_source`, `audience`, `allowed_kind`, `overlap_until` (`MEDULLA-IDENTITY-R001`, `crates/medulla-server-api-knob-config/src/oidc.rs`).
- Rule: an ordered list; an ambiguous or disallowed-kind match fails before dispatch.

### Identity mode record

- Fields: the existing `AuthMode { None, Local, External }`, `IdentityConfig { mode, epoch, issuer_kid_current, local_fallback }` and `ConfigOp::Transition { request: ModeTransition { expected_epoch, to, issuer_kid, local_fallback } }` (`MEDULLA-IDENTITY-R003.4`, `crates/medulla-identity-core-types-store/src/store/modes.rs`).
- Rule: a transition commits by compare-and-set on the epoch (`EpochConflict` on a mismatch); a transition to or from `None` refuses `MODE_TRANSITION_FORBIDDEN`; every session and envelope carries `mode_epoch`.

### Scope bound and run-scope policy node

- Fields: `ScopeBound { policy_iri, allowed_tools, allowed_graphs }` (exists, `crates/medulla-isolation/src/isolation/scope_bound.rs`); graph node class `:RunScopePolicy` with `allowed_tools` and `allowed_graphs` (`MEDULLA-IDENTITY-R008.4`, ontology `core-foundation-v1.ttl`).
- Rule: `policy_iri` is never empty; a missing node is the empty bound.

### Knowledge unit and sharing

- Fields: `KnowledgeUnit { id, owner, version, supersedes, access_labels, share_scope }`, `ShareScope { private, placement, tenant }`, `UnitPrincipal` (exist, `crates/medulla-identity-core-types-relations/src/segment.rs`); payload structs `ShareGrant { node_id, scope, commons, grantees }` and `ShareRevoke { node_id }` (`MEDULLA-IDENTITY-R023.13.1`) carried by the variants `RbacAdminOp::ShareGrant(ShareGrant)` and `RbacAdminOp::ShareRevoke(ShareRevoke)` (`MEDULLA-IDENTITY-R023.13.3`), all in `crates/medulla-identity-core-types/src/acl.rs`.
- Rule: `private` and `commons = true` take no grantees (`commons = true` requires `scope = tenant`); `placement` is refused; `grantees` holds at most 64 ids; node keys are `_owner_id`, `_shared_scope`, `_grants`, `_commons_copy`.

### Typed principal metadata

- Fields: `TypedMetadata` of `Preference`, `ClientMetadata` and `InteractionNetwork`, `PrincipalRef` (`MEDULLA-IDENTITY-R023.7`, `crates/medulla-identity-types/src/identity/metadata.rs`, new).
- Rule: every type has `deny_unknown_fields` and `schema_version`; field bounds are stated in the row.

### Tenancy

- Fields: `TenantParent`, `AccessibleGraphs`, `Marking`, `ReadAudit`, `OwnershipClaim`, `ClaimPreview`, `TenantPredicate` (exist, `crates/medulla-identity-core-types-relations/src/tenancy.rs`).
- Rule: identifiers are validated at construction; an unscopable query is refused.

### Ownership plan (retired)

- Fields: `GraphOwnershipSignals`, `OwnershipDisposition`, `GrantPlanEntry`, `RollbackEntry`, `plan_digest` (`MEDULLA-IDENTITY-R700.1`), `GraphOwnershipPlanReply`, `OwnershipRecord` stored as `IdentityStore.ownership_records` (`MEDULLA-IDENTITY-R700.3`, `MEDULLA-IDENTITY-R700.5`), and the write ledger tables `WRITE_DAYS` and `GRAPH_CREATOR` (`MEDULLA-IDENTITY-R700.7`) (types in `crates/medulla-identity-core-types/src/identity/ownership.rs`).
- Rule: retired with the R700 family (owner decision 2026-12-15, research.md D-12): the owning change deletes these types, the stored records and the ledger wiring with the signal machinery; the tenant graph owner record below is the durable ownership fact.

### Tenant graph owner record

- Fields: the registry entry `owner` of `crates/medulla-core/src/registry.rs` holds the owning tenant as a (kind, id) pair for a `GraphType::Tenant` graph (`MEDULLA-IDENTITY-R765.1`); the caller's level in the owning tenant is the action set of the tenant role the caller holds — reader Read, writer Read and Write, admin Read, Write and Admin (`MEDULLA-IDENTITY-R765.3`); per-graph exception grants are the exact grants `provision_exact_graph_access` writes for the tenant-tree shared links and the explicit elevations (`MEDULLA-IDENTITY-R765.4`, `MEDULLA-IDENTITY-R006`).
- Rule: the record is written at creation and by the one offline upgrade step (`MEDULLA-IDENTITY-R765.6`); no owner is derived from a graph name, and an explicit RBAC Deny is never overridden by a tenant role or a share.

### Delegation, policy bundle, resource access and client session

- Fields: `DelegationRecord` (`MEDULLA-IDENTITY-R701`), `PolicyRuleBundle { schema_version, bundle_id, scope, rules }`, `PolicyBundleScope { tenant, graph }` and `PolicyRule { principal_group, action, resource_scope, effect }` (`MEDULLA-IDENTITY-R702`, `crates/medulla-identity-core-types/src/identity/policy_bundle.rs`, stored as `IdentityStore.policy_bundles`), `ResourceGrant` (`MEDULLA-IDENTITY-R704.1`, kept in `RbacPolicy.resource_grants`) and `ResourceAccessDecision` (`MEDULLA-IDENTITY-R704.2`), all in `crates/medulla-identity-core-types/src/acl.rs` except the policy bundle, the `ClientSession` label (`MEDULLA-IDENTITY-R705`).
- Rule: a bundle binds one scope at most; a decision defaults to deny.

### Session records and approval keys

- Fields: `SessionRecordProjection`, `SessionOp::Liveness`, `InspectReference`, `RenewReference`, `RegisterApprovalKey` (`MEDULLA-IDENTITY-R708` to `MEDULLA-IDENTITY-R713`).
- Rule: no operation takes, returns or logs a raw token; renewal requires the exact global revision.

## Term decisions

A term is reused from an open vocabulary when an equivalent exists; otherwise it is minted in the owning core module with a `skos:exactMatch` or `skos:closeMatch` mapping, and every new class extends a core class.

- `ClientSession` (`MEDULLA-IDENTITY-R705`): minted in the identity pack, extends the engine core session class, `skos:closeMatch prov:Activity`. Its properties map as `principal` to `prov:wasAssociatedWith` (`skos:closeMatch`), `started_at_ms` to `prov:startedAtTime` and `ended_at_ms` to `prov:endedAtTime` (`skos:closeMatch`; the values are epoch milliseconds, not `xsd:dateTime`).
- `Workstream` (`MEDULLA-IDENTITY-R723`): minted in the identity pack, extends the engine core session class, `skos:closeMatch prov:Collection`. One node joins the client sessions of one principal on one workspace digest. The object property `attachedTo` links a `ClientSession` to it and carries `harness`, `attached_at_ms` and `detached_at_ms`. The workspace root path is never stored.
- `RunScopePolicy` (`MEDULLA-IDENTITY-R008.4`): minted in `core-foundation-v1.ttl`, extends the core policy class, `skos:closeMatch odrl:Policy`. `allowed_tools` and `allowed_graphs` have no open-vocabulary equivalent.
- `identity_metadata` module (`MEDULLA-IDENTITY-R023.8`): minted with `Preference`, `ClientMetadata` and `InteractionNetwork`, each extending a core class; `InteractionNetwork` carries `skos:closeMatch foaf:knows` on its relation edge. `Preference` and `ClientMetadata` have no open-vocabulary equivalent.

## State machine types

- Rows `MEDULLA-IDENTITY-R720`, `MEDULLA-IDENTITY-R721`, `MEDULLA-IDENTITY-R722`: each machine type stores one state field and exposes one `apply` (or `step`) function that returns `TransitionRefused` for an illegal transition.
- Deleted fields: the dual-truth flags and literals named in the rows (for example `terminal`, `tombstone`, `reclaimed`, `cancel_requested`, `active`, `revoked`, `destination_installed`).

### State machine fields

- `GovernedChangeMachine`. States: `Proposed`, `Approved`, `Consumed`, `Revoked`, `Expired`. Persisted state: `status` (enum `GovernedStatus`, `crates/medulla-mutation-types-harness-metrics/src/governed_change.rs:117`). `effective_status(now)` derives time expiry for reads.
- `UserStatusMachine`. States: `Active`, `Disabled`, `PendingReset`, `PendingVerification`, `Deprovisioned` (not terminal; the directory re-provisions it). Persisted state: `status` (enum `UserStatus`, `crates/medulla-identity-core-types/src/identity/model.rs`). The directory `active` input and the session `revoked` flag are kept.
- `RbacElevationMachine`. States: `Requested`, `Active`, `Revoked`, `Expired`. Persisted state: `status` (enum `ElevationStatus`, `crates/medulla-identity-types/src/rbac_elevation/ledger.rs:31`). `is_live` is derived.
