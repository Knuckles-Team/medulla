//! Who may administer, broker or set up the identity store: the scope in the token and a
//! standing (MEDULLA-IDENTITY-R765.12).

use super::*;
use medulla_identity_core_types::acl::Grant;

/// A caller with every identity scope in its token.
fn caller(principal: &str) -> IdentityStamp {
    let mut stamp = stamp(IDENTITY_ADMIN_SCOPE);
    stamp.actor.principal_id = principal.to_string();
    stamp.actor.scopes = [IDENTITY_ADMIN_SCOPE, IDENTITY_AUTHENTICATE_SCOPE]
        .map(str::to_string)
        .into();
    stamp
}

fn first_setup() -> (IdentityOp, IdentityStamp) {
    let op = medulla_identity_core_types::identity_fixtures::identity::bootstrap_local_op();
    let mut stamp = caller("svc:unknown");
    stamp.password_hash = Some("$argon2id$bootstrap".to_string());
    (op, stamp)
}

fn agent(id: &str, roles: &[&str]) -> AgentIdentity {
    AgentIdentity {
        agent_id: id.to_string(),
        role: AgentRole::Agent,
        teams: Vec::new(),
        roles: roles.iter().map(|role| role.to_string()).collect(),
    }
}

/// An engine role with Admin on the control graph.
fn give_engine_admin(layer: &mut IsolationLayer, role: &str) {
    for op in [
        RbacAdminOp::AddRole(Role::new(role)),
        RbacAdminOp::AddGrant(Grant {
            role: role.to_string(),
            resource: ResourceSelector::Graph("__control__".to_string()),
            action: RbacAction::Admin,
            effect: GrantEffect::Allow,
        }),
    ] {
        layer.try_rbac_admin_audited(op, actor()).unwrap();
    }
}

const REFUSED: Result<IdentityReply, IdentityStoreError> =
    Err(IdentityStoreError::Refused(IdentityRefusal::NotAuthorized));

// spec: MEDULLA-IDENTITY-R765.12
#[test]
fn the_first_setup_is_open_until_the_system_identity_exists_and_never_again() {
    let (op, stranger) = first_setup();
    let mut fresh = IsolationLayer::new();
    // The caller is admitted; the order of the setup asks for the System identity first.
    assert_ne!(apply(&mut fresh, op.clone(), &stranger), REFUSED);
    let mut none = op.clone();
    if let IdentityOp::Config(ConfigOp::Initialize { request }) = &mut none {
        request.mode = AuthMode::None;
        request.admin_username = None;
    }
    apply(&mut fresh, none, &stranger).unwrap();

    // The bootstrap is used and the store was never initialized: only a standing opens it.
    // Each case has a store of its own: a clone would share the stored policy of the first.
    let used = || {
        let mut used = bootstrapped();
        used.try_register_agent(agent("agent-tenant", &["idm:tenant:acme"]))
            .unwrap();
        give_engine_admin(&mut used, "ops-admin");
        used.try_register_agent(agent("agent-admin", &["ops-admin"]))
            .unwrap();
        used
    };
    for principal in ["svc:unknown", "agent-tenant"] {
        let mut stamp = stranger.clone();
        stamp.actor.principal_id = principal.to_string();
        let mut layer = used();
        assert_eq!(
            apply(&mut layer, op.clone(), &stamp),
            REFUSED,
            "{principal}"
        );
        assert!(layer.rbac().identity_store().config().is_none());
    }
    // The end of the last identity opens nothing again.
    let mut emptied = used();
    for agent in [SYSTEM_AGENT, "agent-tenant", "agent-admin"] {
        emptied.try_unregister_agent(agent).unwrap();
    }
    assert_eq!(apply(&mut emptied, op.clone(), &stranger), REFUSED);
    for principal in [SYSTEM_AGENT, "agent-admin"] {
        let mut stamp = stranger.clone();
        stamp.actor.principal_id = principal.to_string();
        apply(&mut used(), op.clone(), &stamp).unwrap();
    }
}

// spec: MEDULLA-IDENTITY-R765.12
#[test]
fn the_entry_says_by_what_the_caller_was_admitted_and_a_withdrawn_standing_counts_at_once() {
    let mut layer = seeded();
    give_engine_admin(&mut layer, "ops-admin");
    layer
        .try_register_agent(agent("agent-admin", &["ops-admin"]))
        .unwrap();
    let group = |id: &str| {
        IdentityOp::Access(AccessOp::UpsertRole {
            request: RoleUpsert {
                role_id: id.to_string(),
                name: id.to_string(),
                description: None,
                scopes: BTreeSet::new(),
                graph_grants: Vec::new(),
            },
        })
    };
    for (principal, said) in [
        (SYSTEM_AGENT, "admitted_by=system_identity"),
        ("agent-admin", "admitted_by=engine_admin"),
    ] {
        apply(&mut layer, group("probe"), &caller(principal)).unwrap();
        let trail = layer.rbac().identity_store().audit_trail();
        let entry = trail.entries().last().unwrap();
        assert_eq!(
            (entry.actor.as_str(), entry.detail.as_str()),
            (principal, said)
        );
    }
    let mut delegated = caller(SYSTEM_AGENT);
    delegated.actor.delegated = true;
    assert_eq!(apply(&mut layer, group("probe"), &delegated), REFUSED);

    // The standing is asked with each operation, not when the token was made.
    layer.try_register_agent(agent("agent-admin", &[])).unwrap();
    let before = layer.rbac().identity_store().clone();
    let refused = apply(&mut layer, group("other"), &caller("agent-admin"));
    assert_eq!(refused, REFUSED);
    assert_eq!(layer.rbac().identity_store(), &before);
}
