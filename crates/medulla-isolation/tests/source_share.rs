//! Who may use a shared foreign source (MEDULLA-UNIFIED-DATA-PLANE-R765, R769).

use std::collections::BTreeSet;

use medulla_identity_core_types::acl::{
    AgentIdentity, AgentRole, Grant, GrantEffect, RbacAction, ResourceSelector, Role,
};
use medulla_identity_core_types::identity::{
    AuthMode, ConfigOp, CreateUserRequest, IdentityActor, IdentityOp, IdentityStamp,
    InitializeRequest, ScopeClass, ScopeClassifier, Secret, UserKind, UserOp, UserStatus,
    UserStatusChange, IDENTITY_ADMIN_SCOPE, IDENTITY_AUTHENTICATE_SCOPE,
};
use medulla_isolation::isolation::source_share::SharedSource;
use medulla_isolation::isolation::{AuditActor, IsolationLayer};

const NOW: u64 = 1_800_000_000_000;
const SYSTEM: &str = "engine-root";

/// Every scope of the built-in roles is declared, and none has an approver group.
struct Declared;

impl ScopeClassifier for Declared {
    fn class_of(&self, _scope: &str) -> Option<ScopeClass> {
        Some(ScopeClass::Admin)
    }

    fn approver_group_of(&self, _scope: &str) -> Option<&'static str> {
        None
    }
}

fn agent(id: &str, role: AgentRole) -> AgentIdentity {
    AgentIdentity {
        agent_id: id.to_string(),
        role,
        teams: Vec::new(),
        roles: Vec::new(),
    }
}

fn apply(layer: &mut IsolationLayer, op: IdentityOp, scope: &str) {
    let stamp = IdentityStamp::for_actor(IdentityActor {
        principal_id: SYSTEM.to_string(),
        delegated: false,
        scopes: BTreeSet::from([scope.to_string()]),
    });
    layer
        .try_apply_identity(&op, &stamp, NOW, &Declared)
        .unwrap();
}

fn create_person(layer: &mut IsolationLayer, username: &str, principal: &str) {
    let request = CreateUserRequest {
        username: username.to_string(),
        kind: UserKind::Human,
        principal_id: Some(principal.to_string()),
        display_name: None,
        email: None,
        roles: BTreeSet::new(),
        groups: BTreeSet::new(),
        password: Secret::default(),
        must_change: false,
    };
    let op = IdentityOp::User(UserOp::Create { request });
    apply(layer, op, IDENTITY_ADMIN_SCOPE);
}

/// A policy with the System identity and one person of the identity store.
fn seeded() -> IsolationLayer {
    let mut layer = IsolationLayer::new();
    layer
        .try_bootstrap_system_identity(agent(SYSTEM, AgentRole::System))
        .unwrap();
    let request = InitializeRequest {
        mode: AuthMode::None,
        admin_username: None,
        admin_password: Secret::default(),
    };
    let op = IdentityOp::Config(ConfigOp::Initialize { request });
    apply(&mut layer, op, IDENTITY_AUTHENTICATE_SCOPE);
    create_person(&mut layer, "alice", PERSON);
    layer
}

const SOURCE: SharedSource<'static> = SharedSource {
    name: "svc:owner|map",
    role: "foreign-source-use:svc:owner|map",
    resource: "foreign-source:svc:owner|map",
};
const PERSON: &str = "usr:alice";
const PLAIN: &str = "svc:plain";

fn actor() -> AuditActor<'static> {
    AuditActor {
        principal: "svc:owner",
        now_ms: NOW,
        tenant: None,
    }
}

fn named(grantees: &[&str]) -> Vec<String> {
    grantees.iter().map(ToString::to_string).collect()
}

/// A policy with a person of the identity store, a plain agent and the role of the source.
fn shared_policy() -> IsolationLayer {
    let mut layer = seeded();
    layer
        .try_register_agent(agent(PLAIN, AgentRole::Agent))
        .unwrap();
    provision(&mut layer);
    layer
}

fn provision(layer: &mut IsolationLayer) {
    layer.try_add_role(Role::new(SOURCE.role)).unwrap();
    layer
        .try_add_grant(Grant {
            role: SOURCE.role.to_string(),
            resource: ResourceSelector::Graph(SOURCE.resource.to_string()),
            action: RbacAction::Read,
            effect: GrantEffect::Allow,
        })
        .unwrap();
}

/// The principals of `[PERSON, PLAIN]` that hold an exact grant on the source.
fn users(layer: &IsolationLayer) -> Vec<&'static str> {
    let exact = ResourceSelector::Graph(SOURCE.resource.to_string());
    [PERSON, PLAIN]
        .into_iter()
        .filter(|principal| {
            layer.get_identity(principal).is_some_and(|identity| {
                let roles = layer.rbac().expand_roles(&identity.roles);
                let mut grants = layer.rbac().grants().iter();
                grants.any(|grant| grant.resource == exact && roles.contains(&grant.role))
            })
        })
        .collect()
}

fn set_status(layer: &mut IsolationLayer, status: UserStatus) {
    let request = UserStatusChange {
        principal_id: PERSON.to_string(),
        status,
    };
    let op = IdentityOp::User(UserOp::SetStatus { request });
    apply(layer, op, IDENTITY_ADMIN_SCOPE);
}

fn share_lines(layer: &IsolationLayer) -> Vec<String> {
    let trail = layer.rbac().identity_store().audit_trail();
    let entries = trail.page(None, 1_000);
    entries
        .into_iter()
        .map(|entry| entry.detail)
        .filter(|detail| detail.starts_with("foreign source"))
        .collect()
}

// spec: MEDULLA-UNIFIED-DATA-PLANE-R765
#[test]
fn a_share_with_a_person_outlives_every_later_change_of_the_identity_store() {
    let mut layer = shared_policy();
    layer
        .try_share_source(SOURCE, &named(&[PERSON, PLAIN]), actor())
        .unwrap();
    assert_eq!(users(&layer), [PERSON, PLAIN]);
    // Any operation of the store rebuilds the identities it owns.
    create_person(&mut layer, "bob", "usr:bob");
    assert_eq!(users(&layer), [PERSON, PLAIN]);
    // A repeated share writes nothing and is not recorded twice.
    layer
        .try_share_source(SOURCE, &named(&[PERSON]), actor())
        .unwrap();
    assert_eq!(
        share_lines(&layer),
        [
            "foreign source svc:owner|map shared with usr:alice",
            "foreign source svc:owner|map shared with svc:plain"
        ]
    );
}

// spec: MEDULLA-UNIFIED-DATA-PLANE-R765
#[test]
fn a_share_that_names_one_unknown_or_disabled_grantee_reaches_nobody() {
    let mut layer = shared_policy();
    let refused = layer
        .try_share_source(SOURCE, &named(&[PERSON, PLAIN, "svc:nobody"]), actor())
        .unwrap_err();
    assert_eq!(
        refused,
        "INVALID_ARGUMENT: grantee svc:nobody is not a registered principal"
    );
    assert!(users(&layer).is_empty() && share_lines(&layer).is_empty());
    set_status(&mut layer, UserStatus::Disabled);
    let refused = layer
        .try_share_source(SOURCE, &named(&[PLAIN, PERSON]), actor())
        .unwrap_err();
    assert_eq!(
        refused,
        "INVALID_ARGUMENT: grantee usr:alice is not a registered principal"
    );
    assert!(users(&layer).is_empty());
}

// spec: MEDULLA-UNIFIED-DATA-PLANE-R765
#[test]
fn a_disabled_person_uses_nothing_and_a_withdrawal_reaches_it() {
    let mut layer = shared_policy();
    layer
        .try_share_source(SOURCE, &named(&[PERSON]), actor())
        .unwrap();
    set_status(&mut layer, UserStatus::Disabled);
    assert!(users(&layer).is_empty());
    set_status(&mut layer, UserStatus::Active);
    assert_eq!(users(&layer), [PERSON]);
    set_status(&mut layer, UserStatus::Disabled);
    layer
        .try_unshare_source(SOURCE, &named(&[PERSON, PLAIN, "svc:nobody"]), actor())
        .unwrap();
    set_status(&mut layer, UserStatus::Active);
    assert!(users(&layer).is_empty());
}

// spec: MEDULLA-UNIFIED-DATA-PLANE-R769
#[test]
fn a_later_source_of_the_same_name_starts_without_grantees() {
    let mut layer = shared_policy();
    layer
        .try_share_source(SOURCE, &named(&[PERSON, PLAIN]), actor())
        .unwrap();
    assert!(layer.try_end_source_shares(SOURCE, actor()).unwrap() > 0);
    assert!(users(&layer).is_empty());
    provision(&mut layer);
    assert!(users(&layer).is_empty());
    assert_eq!(layer.get_identity(PLAIN).unwrap().roles, [""; 0]);
}

// spec: MEDULLA-UNIFIED-DATA-PLANE-R765
#[test]
fn no_path_writes_a_role_past_the_identity_store() {
    let mut layer = shared_policy();
    let mut identity = layer.get_identity(PERSON).unwrap();
    let before = identity.roles.clone();
    identity.roles.push(SOURCE.role.to_string());
    let refused = layer.try_register_agent(identity).unwrap_err();
    assert!(refused.starts_with("IDENTITY_STORE_MANAGED"), "{refused}");
    assert_eq!(layer.get_identity(PERSON).unwrap().roles, before);
}
