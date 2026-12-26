//! The identity store over the RBAC image.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use super::{AccessLevel, AuditActor, IdentityStoreError, IsolationLayer};
use crate::rbac::RbacPolicy;
use crate::rbac_persist::{
    IdentityBootstrapState, RbacAuthoritySnapshot, RbacPersistError, RbacPolicyStore,
};
use medulla_identity_core_types::identity::*;
use medulla_identity_core_types_relations::denials::DenialSample;
use medulla_identity_core_types_store::store::IdentityStore;
use medulla_protocol_types_result_contract::support_04::GraphType;
use {
    medulla_identity_core_types::acl::AgentIdentity, medulla_identity_core_types::acl::AgentRole,
};
use {
    medulla_identity_core_types::acl::ApplyOwnership,
    medulla_identity_core_types::acl::RollbackOwnership,
};
use {
    medulla_identity_core_types::acl::GrantEffect, medulla_identity_core_types::acl::RbacAction,
    medulla_identity_core_types::acl::RbacAdminOp,
    medulla_identity_core_types::acl::ResourceSelector, medulla_identity_core_types::acl::Role,
};

pub(super) const NOW: u64 = 1_800_000_000_000;
const GRAPH: &str = "g-reports";

pub(super) struct Registry;

impl ScopeClassifier for Registry {
    fn class_of(&self, scope: &str) -> Option<ScopeClass> {
        match scope {
            "kg:read" | "identity:self" | "governance:read" => Some(ScopeClass::User),
            "kg:admin" | "webui:admin" | "identity:admin" | "identity:read" => {
                Some(ScopeClass::Admin)
            }
            "rbac:approve-elevation"
            | "finance:approve-live-order"
            | "governance:approve-schema-repair"
            | "governance:approve-source-authority" => Some(ScopeClass::Approver),
            _ => None,
        }
    }

    fn approver_group_of(&self, scope: &str) -> Option<&'static str> {
        match scope {
            "rbac:approve-elevation" => Some(ELEVATION_APPROVERS_GROUP),
            "finance:approve-live-order" => Some(LIVE_ORDER_APPROVERS_GROUP),
            "governance:approve-schema-repair" => Some(SCHEMA_APPROVERS_GROUP),
            "governance:approve-source-authority" => Some(SOURCE_AUTHORITY_APPROVERS_GROUP),
            _ => None,
        }
    }
}

pub(super) fn stamp(scope: &str) -> IdentityStamp {
    IdentityStamp::for_actor(IdentityActor {
        principal_id: SYSTEM_AGENT.to_string(),
        delegated: false,
        scopes: BTreeSet::from([scope.to_string()]),
    })
}

pub(super) fn apply(
    layer: &mut IsolationLayer,
    op: IdentityOp,
    stamp: &IdentityStamp,
) -> Result<IdentityReply, IdentityStoreError> {
    layer.try_apply_identity(&op, stamp, NOW, &Registry)
}

/// The engine's System identity (`engine-root`) registered through the
/// one-time bootstrap: the store may hold real principals from here on.
pub(super) fn bootstrapped() -> IsolationLayer {
    let mut layer = IsolationLayer::new();
    layer
        .try_bootstrap_system_identity(AgentIdentity {
            agent_id: SYSTEM_AGENT.to_string(),
            role: AgentRole::System,
            teams: Vec::new(),
            roles: Vec::new(),
        })
        .unwrap();
    layer
}

pub(super) const SYSTEM_AGENT: &str = "engine-root";

/// The `reports` role fixture every bootstrap/store test upserts to prove a
/// real role closes the System bootstrap's seed state; `graph_grants` is the
/// one field callers vary (a read grant on [`GRAPH`], or none at all).
pub(super) fn reports_role(graph_grants: Vec<RoleGraphGrant>) -> IdentityOp {
    IdentityOp::Access(AccessOp::UpsertRole {
        request: RoleUpsert {
            role_id: "reports".to_string(),
            name: "reports".to_string(),
            description: None,
            scopes: BTreeSet::from(["kg:read".to_string()]),
            graph_grants,
        },
    })
}

/// A bootstrapped layer whose store is initialized (`none` mode) with `alice`
/// holding a role that may read [`GRAPH`].
pub(super) fn seeded() -> IsolationLayer {
    let mut layer = bootstrapped();
    let init = IdentityOp::Config(ConfigOp::Initialize {
        request: InitializeRequest {
            mode: AuthMode::None,
            admin_username: None,
            admin_password: Secret::default(),
        },
    });
    apply(&mut layer, init, &stamp(IDENTITY_AUTHENTICATE_SCOPE)).unwrap();
    let role = reports_role(vec![RoleGraphGrant {
        resource: ResourceSelector::Graph(GRAPH.to_string()),
        action: RbacAction::Read,
        effect: GrantEffect::Allow,
    }]);
    apply(&mut layer, role, &stamp(IDENTITY_ADMIN_SCOPE)).unwrap();
    let mut create = stamp(IDENTITY_ADMIN_SCOPE);
    create.minted_principal_id = Some("usr:alice".to_string());
    apply(&mut layer, create_user("alice", None), &create).unwrap();
    layer
}

/// `CreateUser` for `username` holding the `reports` role, with an explicit
/// principal id when `principal_id` is given.
pub(super) fn create_user(username: &str, principal_id: Option<&str>) -> IdentityOp {
    IdentityOp::User(UserOp::Create {
        request: CreateUserRequest {
            username: username.to_string(),
            kind: UserKind::Human,
            principal_id: principal_id.map(str::to_string),
            display_name: None,
            email: None,
            roles: BTreeSet::from(["reports".to_string()]),
            groups: BTreeSet::new(),
            password: Secret::default(),
            must_change: false,
        },
    })
}

fn can_read(layer: &IsolationLayer) -> bool {
    layer.check_access(
        "usr:alice",
        GRAPH,
        GraphType::Agent,
        None,
        AccessLevel::Read,
    )
}

fn unbind(change: BindingChange) -> IdentityOp {
    IdentityOp::Access(AccessOp::ChangeUserRole {
        request: UserRoleChange {
            principal_id: "usr:alice".to_string(),
            role_id: "reports".to_string(),
            change,
        },
    })
}

#[test]
fn a_store_role_reaches_the_access_chokepoint_and_its_removal_is_atomic() {
    let mut layer = seeded();
    assert!(
        can_read(&layer),
        "the projected idm:reports grant allows the read"
    );
    let identity = layer.get_identity("usr:alice").unwrap();
    assert!(identity.roles.contains(&"idm:reports".to_string()));
    apply(
        &mut layer,
        unbind(BindingChange::Remove),
        &stamp(IDENTITY_ADMIN_SCOPE),
    )
    .unwrap();
    assert!(
        !can_read(&layer),
        "the RBAC role went with the store binding"
    );
    apply(
        &mut layer,
        unbind(BindingChange::Add),
        &stamp(IDENTITY_ADMIN_SCOPE),
    )
    .unwrap();
    assert!(can_read(&layer));
}

#[test]
fn a_refused_identity_op_changes_neither_the_store_nor_rbac() {
    let mut layer = seeded();
    let before = serde_json::to_string(layer.rbac()).unwrap();
    let refused = apply(
        &mut layer,
        unbind(BindingChange::Remove),
        &stamp(IDENTITY_READ_SCOPE),
    );
    assert_eq!(
        refused,
        Err(IdentityStoreError::Refused(IdentityRefusal::NotAuthorized))
    );
    assert_eq!(serde_json::to_string(layer.rbac()).unwrap(), before);
    assert!(can_read(&layer));
}

#[test]
fn disabling_a_principal_removes_its_rbac_identity() {
    let mut layer = seeded();
    let disable = IdentityOp::User(UserOp::SetStatus {
        request: UserStatusChange {
            principal_id: "usr:alice".to_string(),
            status: UserStatus::Disabled,
        },
    });
    // MEDULLA-IDENTITY-R760.29: what the person sent before, and what waits, is not stored.
    let waits = layer.admitted_rights("usr:alice", None, NOW).unwrap();
    assert_eq!(waits.still_stand(), Ok(()));
    apply(&mut layer, disable, &stamp(IDENTITY_ADMIN_SCOPE)).unwrap();
    let lost = crate::rbac_persist::kept_rights::refusal("its identity");
    assert_eq!(waits.still_stand(), Err(lost));
    assert!(layer.get_identity("usr:alice").is_none());
    assert!(!can_read(&layer));
}

fn actor() -> AuditActor<'static> {
    AuditActor {
        principal: "svc:au",
        now_ms: NOW,
        tenant: None,
    }
}

pub(super) fn agent(id: &str) -> AgentIdentity {
    AgentIdentity {
        agent_id: id.to_string(),
        role: AgentRole::Agent,
        teams: Vec::new(),
        roles: Vec::new(),
    }
}

#[test]
fn register_identity_cannot_overwrite_a_store_principal_and_is_audited_otherwise() {
    let mut layer = seeded();
    assert_eq!(
        layer.try_register_agent_audited(agent("usr:alice"), actor()),
        Err(super::STORE_MANAGED.to_string())
    );
    assert!(can_read(&layer), "the store's identity is untouched");
    let mut forged = agent("agent:x");
    forged.roles = vec!["idm:reports".to_string()];
    assert_eq!(
        layer.try_register_agent_audited(forged, actor()),
        Err(super::STORE_NAMESPACE.to_string())
    );
    let audited_before = layer
        .rbac()
        .identity_store()
        .audit_trail()
        .entries()
        .count();
    layer
        .try_register_agent_audited(agent("agent:planner"), actor())
        .unwrap();
    let trail = layer.rbac().identity_store().audit_trail();
    assert_eq!(trail.entries().count(), audited_before + 1);
    let last = trail.entries().last().unwrap();
    assert_eq!(last.event, IdentityEvent::RbacIdentityRegistered);
    assert_eq!(last.target.as_deref(), Some("agent:planner"));
    assert!(trail.verify().is_ok());
}

#[test]
fn create_user_cannot_take_over_a_registered_principal() {
    let mut layer = seeded();
    layer
        .try_register_agent_audited(agent("graph-os"), actor())
        .unwrap();
    let snapshot =
        |layer: &IsolationLayer, id: &str| serde_json::to_string(&layer.get_identity(id)).unwrap();
    for (username, taken) in [("graphos", "graph-os"), ("root", SYSTEM_AGENT)] {
        let before = snapshot(&layer, taken);
        let refused = apply(
            &mut layer,
            create_user(username, Some(taken)),
            &stamp(IDENTITY_ADMIN_SCOPE),
        );
        assert_eq!(
            refused,
            Err(IdentityStoreError::Refused(IdentityRefusal::Collision)),
            "{taken} is registered outside the store"
        );
        assert_eq!(snapshot(&layer, taken), before, "{taken} kept");
        assert!(!layer.rbac().identity_store().manages(taken));
    }
    assert_eq!(
        layer.get_identity(SYSTEM_AGENT).unwrap().role,
        AgentRole::System
    );
}

/// A layer with an administrator role `ops` and three registered agents: `usr:a` holds `ops`,
/// `usr:b` holds nothing and `usr:c` holds `extra`.
fn ownership_layer() -> IsolationLayer {
    use medulla_identity_core_types::acl::Grant;
    let mut layer = bootstrapped();
    layer
        .try_rbac_admin_audited(RbacAdminOp::AddRole(Role::new("ops")), actor())
        .unwrap();
    layer
        .try_rbac_admin_audited(
            RbacAdminOp::AddGrant(Grant {
                role: "ops".to_string(),
                resource: ResourceSelector::Graph("*".to_string()),
                action: RbacAction::Admin,
                effect: GrantEffect::Allow,
            }),
            actor(),
        )
        .unwrap();
    for (id, roles) in [
        ("usr:a", vec!["ops"]),
        ("usr:b", vec![]),
        ("usr:c", vec!["extra"]),
    ] {
        let mut identity = agent(id);
        identity.roles = roles.into_iter().map(str::to_string).collect();
        layer.try_register_agent_audited(identity, actor()).unwrap();
    }
    layer
}

fn roles_of(layer: &IsolationLayer, id: &str) -> Vec<String> {
    layer.agents[id].roles.clone()
}

fn plan_entry(
    principal: &str,
    disposition: OwnershipDisposition,
    roles: &[&str],
) -> GrantPlanEntry {
    GrantPlanEntry {
        schema_version: OWNERSHIP_SCHEMA_VERSION,
        principal: principal.to_string(),
        disposition,
        full_role_set: roles.iter().map(|role| role.to_string()).collect(),
    }
}

fn apply_op(graph: &str, plan: Vec<GrantPlanEntry>) -> ApplyOwnership {
    ApplyOwnership {
        graph: graph.to_string(),
        plan_digest: plan_digest(&plan),
        plan,
        signals_digest: "a".repeat(64),
    }
}

// spec: MEDULLA-IDENTITY-R700.4
// spec: MEDULLA-IDENTITY-R700.5
#[test]
fn ownership_refusals_change_nothing() {
    let mut layer = ownership_layer();
    let before: Vec<_> = ["usr:a", "usr:b", "usr:c"]
        .iter()
        .map(|id| roles_of(&layer, id))
        .collect();
    let unchanged = |layer: &IsolationLayer| {
        let now: Vec<_> = ["usr:a", "usr:b", "usr:c"]
            .iter()
            .map(|id| roles_of(layer, id))
            .collect();
        assert_eq!(now, before);
    };

    // (1) a digest that is not the plan's, an unregistered principal.
    let mut tampered = apply_op(
        "g",
        vec![plan_entry(
            "usr:b",
            OwnershipDisposition::Reader,
            &["graph:g:reader"],
        )],
    );
    tampered.plan_digest = "0".repeat(64);
    let refused = layer
        .try_apply_ownership_audited(tampered, actor())
        .unwrap_err();
    assert!(refused.starts_with("INVALID_ARGUMENT"), "{refused}");
    let ghost = apply_op(
        "g",
        vec![plan_entry(
            "usr:ghost",
            OwnershipDisposition::Reader,
            &["graph:g:reader"],
        )],
    );
    let refused = layer
        .try_apply_ownership_audited(ghost, actor())
        .unwrap_err();
    assert!(refused.starts_with("INVALID_ARGUMENT"), "{refused}");
    unchanged(&layer);

    // (2) a role of another graph.
    let widening = apply_op(
        "g",
        vec![plan_entry(
            "usr:b",
            OwnershipDisposition::Owner,
            &["graph:other:owner"],
        )],
    );
    let refused = layer
        .try_apply_ownership_audited(widening, actor())
        .unwrap_err();
    assert!(
        refused.starts_with("OWNERSHIP_WIDENS_TENANT: "),
        "{refused}"
    );
    unchanged(&layer);

    // (3) the only administrator is demoted to a reader.
    let demoting = apply_op(
        "g",
        vec![plan_entry(
            "usr:a",
            OwnershipDisposition::Reader,
            &["graph:g:reader"],
        )],
    );
    let refused = layer
        .try_apply_ownership_audited(demoting, actor())
        .unwrap_err();
    assert!(refused.starts_with("OWNERSHIP_LAST_ADMIN: "), "{refused}");
    unchanged(&layer);

    // A rollback of an unknown plan.
    let unknown = RollbackOwnership {
        graph: "g".to_string(),
        plan_digest: "f".repeat(64),
    };
    let refused = layer
        .try_rollback_ownership_audited(unknown, actor())
        .unwrap_err();
    assert!(refused.starts_with("OWNERSHIP_NO_ROLLBACK: "), "{refused}");
    unchanged(&layer);

    // A valid plan applies, stores its record, and rolls back exactly once.
    let plan = vec![
        plan_entry(
            "usr:a",
            OwnershipDisposition::Owner,
            &["graph:g:owner", "ops"],
        ),
        plan_entry("usr:b", OwnershipDisposition::Reader, &["graph:g:reader"]),
        plan_entry(
            "usr:c",
            OwnershipDisposition::Writer,
            &["extra", "graph:g:writer"],
        ),
    ];
    let valid = apply_op("g", plan);
    let digest = valid.plan_digest.clone();
    assert_eq!(
        layer.try_apply_ownership_audited(valid.clone(), actor()),
        Ok(3)
    );
    assert_eq!(
        roles_of(&layer, "usr:b"),
        vec!["graph:g:reader".to_string()]
    );
    let record = layer
        .rbac()
        .identity_store()
        .ownership_record("g", &digest)
        .unwrap()
        .clone();
    assert_eq!(record.actor, "svc:au");
    assert_eq!(record.applied_at_ms, NOW);
    assert!(!record.rolled_back);
    // The same live plan is not applied twice: that would overwrite the true prior sets.
    let refused = layer
        .try_apply_ownership_audited(valid, actor())
        .unwrap_err();
    assert!(refused.starts_with("OWNERSHIP_NO_ROLLBACK: "), "{refused}");

    let rollback = RollbackOwnership {
        graph: "g".to_string(),
        plan_digest: digest.clone(),
    };
    layer
        .try_rollback_ownership_audited(rollback.clone(), actor())
        .unwrap();
    unchanged(&layer);
    assert!(
        layer
            .rbac()
            .identity_store()
            .ownership_record("g", &digest)
            .unwrap()
            .rolled_back
    );
    let refused = layer
        .try_rollback_ownership_audited(rollback, actor())
        .unwrap_err();
    assert!(refused.starts_with("OWNERSHIP_NO_ROLLBACK: "), "{refused}");
}

#[test]
fn rbac_admin_cannot_touch_the_store_namespace_and_is_audited_otherwise() {
    let mut layer = seeded();
    let refused =
        layer.try_rbac_admin_audited(RbacAdminOp::RemoveRole("idm:reports".to_string()), actor());
    assert_eq!(refused, Err(super::STORE_NAMESPACE.to_string()));
    assert!(can_read(&layer));
    layer
        .try_rbac_admin_audited(RbacAdminOp::AddRole(Role::new("ops")), actor())
        .unwrap();
    let last = layer
        .rbac()
        .identity_store()
        .audit_trail()
        .entries()
        .last()
        .cloned()
        .unwrap();
    assert_eq!(last.event, IdentityEvent::RbacPolicyChanged);
    assert_eq!(last.target.as_deref(), Some("ops"));
}

struct FailingStore;

impl RbacPolicyStore for FailingStore {
    fn load(
        &self,
    ) -> Result<
        (
            RbacPolicy,
            BTreeMap<String, AgentIdentity>,
            IdentityBootstrapState,
        ),
        RbacPersistError,
    > {
        Err(RbacPersistError::IncompleteState("test store"))
    }

    fn compare_and_save(
        &self,
        _expected_revision: u64,
        _policy: &RbacPolicy,
        _identities: &BTreeMap<String, AgentIdentity>,
        _bootstrap: IdentityBootstrapState,
    ) -> Result<u64, RbacPersistError> {
        Err(RbacPersistError::IncompleteState("disk full"))
    }

    fn authority_snapshot(&self) -> Result<RbacAuthoritySnapshot, RbacPersistError> {
        Err(RbacPersistError::IncompleteState("test store"))
    }
}

// spec: MEDULLA-IDENTITY-R002
#[test]
fn a_failed_write_rolls_back_the_store_and_the_projection_together() {
    let mut layer = seeded();
    let before = serde_json::to_string(layer.rbac()).unwrap();
    let working_store = layer.persist.clone();
    layer.persist = Some(Arc::new(FailingStore));
    assert!(
        !can_read(&layer),
        "unreadable authority cannot allow access"
    );
    let outcome = apply(
        &mut layer,
        unbind(BindingChange::Remove),
        &stamp(IDENTITY_ADMIN_SCOPE),
    );
    assert!(matches!(outcome, Err(IdentityStoreError::Persist(_))));
    assert_eq!(serde_json::to_string(layer.rbac()).unwrap(), before);
    assert!(!can_read(&layer), "failed authority reads remain denied");
    let audited = layer.try_rbac_admin_audited(RbacAdminOp::AddRole(Role::new("ops")), actor());
    assert!(audited.is_err());
    assert_eq!(
        serde_json::to_string(layer.rbac()).unwrap(),
        before,
        "nor its audit entry"
    );
    layer.persist = working_store;
    assert!(can_read(&layer), "the durable image was not changed");
}

#[test]
fn a_denial_sample_lands_in_the_trail() {
    let mut layer = seeded();
    let sample = DenialSample {
        at_ms: NOW,
        principal: "usr:mallory".to_string(),
        action: "kg:write".to_string(),
        reason: "ACCESS_DENIED".to_string(),
    };
    layer.try_record_denials(vec![sample], 2).unwrap();
    let entries: Vec<_> = layer
        .rbac()
        .identity_store()
        .audit_trail()
        .entries()
        .cloned()
        .collect();
    let denied: Vec<_> = entries
        .iter()
        .filter(|entry| entry.event == IdentityEvent::AccessDenied)
        .collect();
    assert_eq!(denied.len(), 2);
    assert_eq!(denied[1].detail, "dropped=2");
}

#[path = "identity_store_tests/tenant_and_audit.rs"]
mod tenant_and_audit;

#[test]
fn stale_policy_writer_cannot_restore_a_revoked_session() {
    let layer = seeded();
    let store = layer.policy_store().unwrap();
    let snapshot = store.authority_snapshot().unwrap();
    let hash = "0".repeat(64);
    let mut value = serde_json::to_value(snapshot.policy()).unwrap();
    value["identity"]["sessions"][&hash] = serde_json::to_value(SessionRecord {
        session_hash: hash.clone(),
        original_scopes: None,
        session_ref: None,
        session_tenant: None,
        principal_id: "usr:alice".into(),
        created_at_ms: NOW - 10,
        last_seen_at_ms: NOW - 10,
        idle_expires_at_ms: NOW + 100,
        absolute_expires_at_ms: NOW + 1000,
        auth_methods: vec!["pwd".into()],
        mfa_pending: false,
        mfa_at_ms: None,
        ip_prefix: None,
        revoked_at_ms: None,
        revoke_reason: None,
        mode_epoch: 0,
    })
    .unwrap();
    let policy = serde_json::from_value(value).unwrap();
    store
        .compare_and_save(
            snapshot.revision(),
            &policy,
            snapshot.identities(),
            snapshot.bootstrap(),
        )
        .unwrap();
    let mut current = IsolationLayer::with_policy_store(Arc::clone(&store)).unwrap();
    let mut stale = current.clone();
    apply(
        &mut current,
        IdentityOp::Session(SessionOp::RevokeAll {
            request: ObjectRef {
                id: "usr:alice".into(),
            },
        }),
        &stamp(IDENTITY_ADMIN_SCOPE),
    )
    .unwrap();
    let committed = store.authority_snapshot().unwrap();
    let persisted = serde_json::to_value(committed.policy()).unwrap();
    assert_eq!(
        persisted["identity"]["sessions"][&hash]["revoked_at_ms"],
        NOW
    );
    assert!(stale
        .try_add_role(Role::new("unrelated-role"))
        .unwrap_err()
        .contains("RBAC_STALE_REVISION"));
    let after = store.authority_snapshot().unwrap();
    assert_eq!(after.revision(), committed.revision());
    assert_eq!(serde_json::to_value(after.policy()).unwrap(), persisted);
    assert_eq!(after.bootstrap(), IdentityBootstrapState::Consumed);
}

// spec: MEDULLA-TYPED-PACKS-R085.1
#[test]
fn failed_session_touch_persistence_publishes_no_record_projection() {
    // Existing none-mode store fixture exercises persistence, not served admission.
    let mut layer = seeded();
    let mut owner_stamp = stamp(IDENTITY_AUTHENTICATE_SCOPE);
    owner_stamp.token_hashes = vec!["session-record-hash".into()];
    owner_stamp.minted_session_ref = Some("ses:stored-record".into());
    owner_stamp.session_tenant = Some("tenant-record".into());
    let request = SessionTouch {
        refresh: None,
        session_token: Secret::default(),
        code: Secret::default(),
    };
    apply(
        &mut layer,
        IdentityOp::Credential(CredentialOp::BootstrapSession {
            request: request.clone(),
        }),
        &owner_stamp,
    )
    .unwrap();
    let op = IdentityOp::Session(SessionOp::Resolve { request });
    let before = serde_json::to_string(layer.rbac()).unwrap();
    let working_store = layer.persist.clone();
    layer.persist = Some(Arc::new(FailingStore));
    let outcome = layer.try_apply_identity(&op, &owner_stamp, NOW + 61_000, &Registry);
    assert!(
        matches!(outcome, Err(IdentityStoreError::Persist(error)) if error.contains("disk full"))
    );
    assert_eq!(serde_json::to_string(layer.rbac()).unwrap(), before);
    layer.persist = working_store;
    let IdentityReply::Resolution(reply) = layer
        .try_apply_identity(&op, &owner_stamp, NOW + 61_000, &Registry)
        .unwrap()
    else {
        panic!("expected resolution")
    };
    assert_eq!(
        reply.session_record.unwrap().session_ref,
        "ses:stored-record"
    );
}

// spec: MEDULLA-IDENTITY-R002
#[test]
fn identity_write_records_tenant_and_the_authorization_digest_change() {
    let mut layer = seeded();
    let store = layer.policy_store().unwrap();
    let version = store.current_version().unwrap();
    let refused = apply(
        &mut layer,
        create_user("eve", Some("usr:eve")),
        &stamp(IDENTITY_READ_SCOPE),
    );
    assert!(refused.is_err(), "the read scope cannot create users");
    assert_eq!(
        store.current_version().unwrap(),
        version,
        "a refusal saves nothing"
    );
    let before = store.authority_snapshot().unwrap();
    let before_digest = format!("{}:{}", before.policy_digest(), before.identity_digest());
    let mut create = stamp(IDENTITY_ADMIN_SCOPE);
    create.minted_principal_id = Some("usr:bob".to_string());
    create.session_tenant = Some("tenant:homelab".to_string());
    apply(&mut layer, create_user("bob", Some("usr:bob")), &create).unwrap();
    let after = store.authority_snapshot().unwrap();
    let after_digest = format!("{}:{}", after.policy_digest(), after.identity_digest());
    let (saved, _, _) = store.load().unwrap();
    let trail = saved.identity_store().audit_trail();
    assert!(trail.verify().is_ok());
    let entry = trail
        .entries()
        .filter(|entry| entry.event == IdentityEvent::UserCreated)
        .last()
        .unwrap();
    assert_eq!(entry.tenant.as_deref(), Some("tenant:homelab"));
    let change = entry
        .authorization_digest
        .as_ref()
        .expect("the write names the authorization digest change");
    assert_eq!(change.from.as_deref(), Some(before_digest.as_str()));
    assert_eq!(change.to.as_deref(), Some(after_digest.as_str()));
    assert_ne!(change.from, change.to, "the recompute moved the image");
}

#[path = "identity_store_tests/admission.rs"]
mod admission;
mod approval_keys;
mod delegation_bound;
mod delegation_rows;
#[path = "identity_store_tests/session_evidence.rs"]
mod session_evidence;

#[test]
fn admin_capability_refuses_missing_or_unreadable_authority() {
    let mut layer = IsolationLayer::new();
    layer
        .try_register_agent(AgentIdentity {
            agent_id: "system".into(),
            role: AgentRole::System,
            teams: vec![],
            roles: vec![],
        })
        .unwrap();
    assert!(layer.has_admin_capability("system"));
    layer.persist = Some(Arc::new(FailingStore));
    assert!(!layer.has_admin_capability("system"));
    layer.persist = None;
    assert!(!layer.has_admin_capability("system"));
}

fn durable_fixture_dir(label: &str) -> std::path::PathBuf {
    let nonce = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    std::env::temp_dir().join(format!("{label}-{}-{nonce}", std::process::id()))
}

/// The seeded store with a session of `owner`, the registered System identity that brokers it.
fn session_fixture(owner: &IdentityStamp) -> IsolationLayer {
    let mut fixture = seeded();
    fixture
        .try_register_agent(AgentIdentity {
            role: AgentRole::System,
            ..agent(&owner.actor.principal_id)
        })
        .unwrap();
    apply(
        &mut fixture,
        IdentityOp::Credential(CredentialOp::BootstrapSession {
            request: SessionTouch {
                refresh: None,
                session_token: Secret::default(),
                code: Secret::default(),
            },
        }),
        owner,
    )
    .unwrap();
    fixture
}

// spec: MEDULLA-IDENTITY-R704.1
#[test]
fn resource_grant_survives_reopen_and_revoke_is_audited() {
    use crate::rbac_persist::test_support::open_test_store;
    use {
        medulla_identity_core_types::acl::ResourceGrant,
        medulla_identity_core_types::acl::ResourceGrantSubject,
        medulla_identity_core_types::acl::ResourceProtocol,
    };

    let grant = ResourceGrant::new(
        ResourceGrantSubject::Principal("usr:alice".to_string()),
        "github-mcp".to_string(),
        ResourceProtocol::Mcp,
        "create_issue".to_string(),
        vec!["kg:read".to_string()],
        NOW,
        NOW + 60_000,
    )
    .unwrap();
    let subjects = [ResourceGrantSubject::Principal("usr:alice".to_string())];
    let held = |layer: &IsolationLayer| {
        layer
            .rbac()
            .resource_grants()
            .matching(
                &subjects,
                "github-mcp",
                ResourceProtocol::Mcp,
                "create_issue",
            )
            .count()
    };
    let audit_len = |layer: &IsolationLayer| {
        layer
            .rbac()
            .identity_store()
            .audit_trail()
            .entries()
            .count()
    };
    let dir = durable_fixture_dir("resource-grant");
    {
        let source = seeded()
            .policy_store()
            .unwrap()
            .authority_snapshot()
            .unwrap();
        let disk = open_test_store(&dir).unwrap();
        let empty = disk.authority_snapshot().unwrap();
        disk.compare_and_save(
            empty.revision(),
            source.policy(),
            source.identities(),
            source.bootstrap(),
        )
        .unwrap();
        let mut layer = IsolationLayer::with_policy_store(Arc::new(disk)).unwrap();
        let before = (layer.policy_revision(), audit_len(&layer));
        assert_eq!(
            layer.try_rbac_admin_audited(RbacAdminOp::GrantResource(grant.clone()), actor()),
            Ok(true)
        );
        assert_eq!(held(&layer), 1);
        assert!(layer.policy_revision() > before.0);
        assert_eq!(audit_len(&layer), before.1 + 1);
        let last = layer
            .rbac()
            .identity_store()
            .audit_trail()
            .entries()
            .last()
            .cloned()
            .unwrap();
        assert_eq!(last.event, IdentityEvent::RbacPolicyChanged);
        assert_eq!(last.target.as_deref(), Some(grant.grant_id.as_str()));
    }
    {
        // The grant reopens from the durable image.
        let mut reopened =
            IsolationLayer::with_policy_store(Arc::new(open_test_store(&dir).unwrap())).unwrap();
        assert_eq!(held(&reopened), 1);
        let before = audit_len(&reopened);
        assert_eq!(
            reopened.try_rbac_admin_audited(
                RbacAdminOp::RevokeResource {
                    grant_id: grant.grant_id.clone()
                },
                actor()
            ),
            Ok(true)
        );
        assert_eq!(held(&reopened), 0);
        assert_eq!(audit_len(&reopened), before + 1);
        // An unknown id changes nothing, and is still audited.
        assert_eq!(
            reopened.try_rbac_admin_audited(
                RbacAdminOp::RevokeResource {
                    grant_id: grant.grant_id.clone()
                },
                actor()
            ),
            Ok(false)
        );
        assert_eq!(audit_len(&reopened), before + 2);
    }
    {
        let reopened =
            IsolationLayer::with_policy_store(Arc::new(open_test_store(&dir).unwrap())).unwrap();
        assert_eq!(held(&reopened), 0);
        assert!(!reopened
            .rbac()
            .resource_grants()
            .names_resource("github-mcp"));
    }
    // A grant whose id does not derive from its fields is refused and stores nothing.
    let mut forged = grant.clone();
    forged.operation = "delete_repo".to_string();
    let mut layer = seeded();
    assert!(layer
        .try_rbac_admin_audited(RbacAdminOp::GrantResource(forged), actor())
        .is_err());
    assert_eq!(held(&layer), 0);
}
