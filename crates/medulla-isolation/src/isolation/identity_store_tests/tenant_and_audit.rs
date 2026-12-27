use super::*;

const TENANT_GRAPH: &str = "tenant__homelab__default";

fn tenant_access(layer: &IsolationLayer) -> bool {
    layer.check_access(
        "usr:alice",
        TENANT_GRAPH,
        GraphType::Tenant,
        Some("homelab"),
        AccessLevel::Write,
    )
}

/// MEDULLA-IDENTITY-R765.4: tenant membership is issued by binding the
/// principal to the engine's tenant role. The store creates the role with
/// exactly the engine-issued authority — the commons Read exception of
/// MEDULLA-IDENTITY-R006 — and the binding with it; graph creation provisions
/// nothing and no other grant is written.
fn issue_membership(
    layer: &mut IsolationLayer,
    principal: &str,
    role_id: &str,
) -> Result<IdentityReply, IdentityStoreError> {
    apply(
        layer,
        IdentityOp::Access(AccessOp::ChangeUserRole {
            request: UserRoleChange {
                principal_id: principal.to_string(),
                role_id: role_id.to_string(),
                change: BindingChange::Add,
            },
        }),
        &stamp(IDENTITY_ADMIN_SCOPE),
    )
}

fn provision(layer: &mut IsolationLayer) {
    issue_membership(layer, "usr:alice", "tenant:homelab").unwrap();
}

fn refresh(layer: &mut IsolationLayer) {
    apply(
        layer,
        reports_role(Vec::new()),
        &stamp(IDENTITY_ADMIN_SCOPE),
    )
    .unwrap();
}

/// Apply `op` as an identity administrator, then re-project the store.
fn admin_then_refresh(layer: &mut IsolationLayer, op: IdentityOp) {
    apply(layer, op, &stamp(IDENTITY_ADMIN_SCOPE)).unwrap();
    refresh(layer);
}

/// Alice has no tenant access, and membership issuance cannot restore it.
fn assert_tenant_closed(layer: &mut IsolationLayer) {
    assert!(!tenant_access(layer));
    assert!(!layer.holds_tenant_role("usr:alice"));
    assert!(issue_membership(layer, "usr:alice", "tenant:homelab").is_err());
}

/// The saved image, after checking that the saved identity of `principal`
/// equals the store's projection of it.
fn saved_principal(layer: &IsolationLayer, principal: &str) -> (RbacPolicy, AgentIdentity) {
    let (policy, identities, _) = layer.policy_store().unwrap().load().unwrap();
    assert_eq!(
        serde_json::to_value(&policy.identity_store().rbac_projection().identities[principal])
            .unwrap(),
        serde_json::to_value(&identities[principal]).unwrap()
    );
    let identity = identities[principal].clone();
    (policy, identity)
}

#[test]
fn managed_tenant_binding_survives_projection_and_is_in_the_saved_store() {
    let mut layer = seeded();
    assert!(!layer.holds_tenant_role("usr:alice"));
    provision(&mut layer);
    assert!(layer.holds_tenant_role("usr:alice"));
    assert!(tenant_access(&layer));
    refresh(&mut layer);
    assert!(tenant_access(&layer));
    let (_, alice) = saved_principal(&layer, "usr:alice");
    assert!(alice.roles.contains(&"idm:tenant:homelab".to_string()));
    assert!(!alice.roles.contains(&"tenant:homelab".to_string()));
}

#[test]
fn tenant_binding_revocation_and_disable_survive_later_projection() {
    let mut layer = seeded();
    provision(&mut layer);
    apply(
        &mut layer,
        IdentityOp::Access(AccessOp::ChangeUserRole {
            request: UserRoleChange {
                principal_id: "usr:alice".to_string(),
                role_id: "tenant:homelab".to_string(),
                change: BindingChange::Remove,
            },
        }),
        &stamp(IDENTITY_ADMIN_SCOPE),
    )
    .unwrap();
    refresh(&mut layer);
    assert!(!tenant_access(&layer));
    provision(&mut layer);
    admin_then_refresh(
        &mut layer,
        IdentityOp::User(UserOp::SetStatus {
            request: UserStatusChange {
                principal_id: "usr:alice".to_string(),
                status: UserStatus::Disabled,
            },
        }),
    );
    assert_tenant_closed(&mut layer);
}

#[test]
fn managed_tenant_provisioning_does_not_import_existing_projected_roles() {
    let mut layer = seeded();
    let mut forged = layer.get_identity("usr:alice").unwrap().clone();
    forged.roles.push("unrelated-admin".to_string());
    // The older registration can not change a principal of the identity store.
    let refused = layer.try_register_agent(forged).unwrap_err();
    assert!(refused.starts_with("IDENTITY_STORE_MANAGED"), "{refused}");
    provision(&mut layer);
    assert!(!layer
        .get_identity("usr:alice")
        .unwrap()
        .roles
        .contains(&"unrelated-admin".to_string()));
}

#[test]
fn conflicting_tenant_role_cannot_smuggle_scopes_into_a_creator() {
    let mut layer = seeded();
    apply(
        &mut layer,
        IdentityOp::Access(AccessOp::UpsertRole {
            request: RoleUpsert {
                role_id: "tenant:homelab".to_string(),
                name: "collision".to_string(),
                description: None,
                scopes: BTreeSet::from(["identity:admin".to_string()]),
                graph_grants: Vec::new(),
            },
        }),
        &stamp(IDENTITY_ADMIN_SCOPE),
    )
    .unwrap();
    let before = serde_json::to_string(layer.rbac()).unwrap();
    assert!(issue_membership(&mut layer, "usr:alice", "tenant:homelab").is_err());
    assert_eq!(serde_json::to_string(layer.rbac()).unwrap(), before);
    assert!(!tenant_access(&layer));
}

// spec: MEDULLA-IDENTITY-R002
#[test]
fn failed_managed_tenant_save_rolls_back_binding_and_projection() {
    let mut layer = seeded();
    let before = serde_json::to_string(layer.rbac()).unwrap();
    let identity = layer.get_identity("usr:alice").unwrap().clone();
    layer.persist = Some(Arc::new(FailingStore));
    assert!(issue_membership(&mut layer, "usr:alice", "tenant:homelab").is_err());
    assert_eq!(serde_json::to_string(layer.rbac()).unwrap(), before);
    assert_eq!(
        serde_json::to_value(layer.get_identity("usr:alice").unwrap()).unwrap(),
        serde_json::to_value(identity).unwrap()
    );
    assert!(!tenant_access(&layer));
}

fn absent_grant() -> medulla_identity_core_types::acl::Grant {
    medulla_identity_core_types::acl::Grant {
        role: "absent".to_string(),
        resource: ResourceSelector::Graph("absent".to_string()),
        action: RbacAction::Read,
        effect: GrantEffect::Allow,
    }
}

#[test]
fn no_op_grant_removal_saves_its_audit_entry() {
    let mut layer = seeded();
    let store = layer.policy_store().unwrap();
    let version = store.current_version().unwrap();
    assert!(!layer
        .try_rbac_admin_audited(RbacAdminOp::RemoveGrant(absent_grant()), actor())
        .unwrap());
    assert_eq!(store.current_version().unwrap(), version + 1);
    let (saved, _, _) = store.load().unwrap();
    assert_eq!(saved.identity_store(), layer.rbac().identity_store());
    assert_eq!(
        saved
            .identity_store()
            .audit_trail()
            .entries()
            .last()
            .unwrap()
            .target
            .as_deref(),
        Some("absent")
    );
}

// spec: MEDULLA-IDENTITY-R002
#[test]
fn failed_no_op_grant_audit_save_rolls_back_the_audit_entry() {
    let mut layer = seeded();
    let before = serde_json::to_string(layer.rbac()).unwrap();
    layer.persist = Some(Arc::new(FailingStore));
    assert!(layer
        .try_rbac_admin_audited(RbacAdminOp::RemoveGrant(absent_grant()), actor())
        .is_err());
    assert_eq!(serde_json::to_string(layer.rbac()).unwrap(), before);
}

// spec: MEDULLA-IDENTITY-R002
#[test]
fn rbac_admin_entry_names_the_authorization_digest_change() {
    let mut layer = seeded();
    let store = layer.policy_store().unwrap();
    let before = store.authority_snapshot().unwrap();
    layer
        .try_rbac_admin_audited(RbacAdminOp::AddRole(Role::new("ops")), actor())
        .unwrap();
    let after = store.authority_snapshot().unwrap();
    // The next identity save commits the annotation of the earlier entry.
    layer
        .try_rbac_admin_audited(RbacAdminOp::AddRole(Role::new("ops2")), actor())
        .unwrap();
    let (saved, _, _) = store.load().unwrap();
    let entry = saved
        .identity_store()
        .audit_trail()
        .entries()
        .find(|entry| entry.target.as_deref() == Some("ops"))
        .unwrap();
    assert_eq!(entry.event, IdentityEvent::RbacPolicyChanged);
    let change = entry.authorization_digest.as_ref().unwrap();
    assert_eq!(
        change.from.as_deref(),
        Some(format!("{}:{}", before.policy_digest(), before.identity_digest()).as_str())
    );
    assert_eq!(
        change.to.as_deref(),
        Some(format!("{}:{}", after.policy_digest(), after.identity_digest()).as_str())
    );
}

#[test]
fn tenant_role_removal_does_not_reappear_on_unrelated_identity_writes() {
    let mut layer = seeded();
    provision(&mut layer);
    apply(
        &mut layer,
        IdentityOp::Access(AccessOp::RemoveRole {
            request: ObjectRef {
                id: "tenant:homelab".to_string(),
            },
        }),
        &stamp(IDENTITY_ADMIN_SCOPE),
    )
    .unwrap();
    refresh(&mut layer);
    assert!(!tenant_access(&layer));
}

#[test]
fn revoked_tenant_grants_are_not_recreated_or_overwritten_by_membership() {
    let mut layer = seeded();
    provision(&mut layer);
    // The membership issued the commons Read exception with the role
    // (MEDULLA-IDENTITY-R006). An administrator revokes it.
    admin_then_refresh(
        &mut layer,
        IdentityOp::Access(AccessOp::UpsertRole {
            request: RoleUpsert {
                role_id: "tenant:homelab".to_string(),
                name: "tenant:homelab".to_string(),
                description: None,
                scopes: BTreeSet::new(),
                graph_grants: Vec::new(),
            },
        }),
    );
    // The revoked grant stays revoked: re-issuing membership refuses rather
    // than recreating or overwriting it — the role no longer holds exactly
    // the engine-issued authority.
    assert!(issue_membership(&mut layer, "usr:alice", "tenant:homelab").is_err());
    let (policy, _) = saved_principal(&layer, "usr:alice");
    assert!(
        !policy
            .grants()
            .iter()
            .any(|grant| grant.role == "idm:tenant:homelab"),
        "the revoked grant is not recreated or overwritten"
    );
    // The tenant graph access is the ROLE's: revoking the exception grant
    // does not close it — revoking the membership does (the revocation test
    // above). MEDULLA-IDENTITY-R765.3.
    assert!(tenant_access(&layer));
}

// spec: MEDULLA-IDENTITY-R006
#[test]
fn membership_issuance_records_the_commons_read_exception() {
    let mut layer = seeded();
    // MEDULLA-IDENTITY-R765.4: the commons Read is the exception grant issued
    // with the tenant membership role — graph creation provisions nothing,
    // and the membership is the one issuance that records it.
    provision(&mut layer);
    refresh(&mut layer);
    let (policy, alice) = saved_principal(&layer, "usr:alice");
    assert!(alice.roles.contains(&"idm:tenant:homelab".to_string()));
    let held: Vec<_> = policy
        .grants()
        .iter()
        .filter(|grant| grant.role == "idm:tenant:homelab")
        .cloned()
        .collect();
    assert_eq!(
        held.len(),
        1,
        "the membership issued exactly one grant: the commons Read exception"
    );
    assert_eq!(
        held[0].resource,
        ResourceSelector::Graph("__commons__".to_string())
    );
    assert_eq!(held[0].action, RbacAction::Read);
    assert_eq!(held[0].effect, GrantEffect::Allow);
    // The member reads the shared commons and never writes it.
    assert!(layer.check_access(
        "usr:alice",
        "__commons__",
        GraphType::Commons,
        None,
        AccessLevel::Read
    ));
    assert!(!layer.check_access(
        "usr:alice",
        "__commons__",
        GraphType::Commons,
        None,
        AccessLevel::Write
    ));
}

#[test]
fn managed_service_tenant_binding_survives_projection_and_persistence() {
    const SERVICE: &str = "svc:tenant-worker";
    let mut layer = seeded();
    apply(
        &mut layer,
        IdentityOp::User(UserOp::Create {
            request: CreateUserRequest {
                username: "tenant-worker".to_string(),
                kind: UserKind::Service,
                principal_id: Some(SERVICE.to_string()),
                display_name: None,
                email: None,
                roles: BTreeSet::new(),
                groups: BTreeSet::new(),
                password: Secret::default(),
                must_change: false,
            },
        }),
        &stamp(IDENTITY_ADMIN_SCOPE),
    )
    .unwrap();
    issue_membership(&mut layer, SERVICE, "tenant:homelab").unwrap();
    refresh(&mut layer);
    assert!(layer.check_access(
        SERVICE,
        TENANT_GRAPH,
        GraphType::Tenant,
        Some("homelab"),
        AccessLevel::Write,
    ));
    assert!(!layer.check_access(
        SERVICE,
        "tenant__other__default",
        GraphType::Tenant,
        Some("other"),
        AccessLevel::Write,
    ));
    let (policy, service) = saved_principal(&layer, SERVICE);
    let store = policy.identity_store();
    assert_eq!(store.kind_of(SERVICE), Some(UserKind::Service));
    assert_eq!(service.roles, vec!["idm:tenant:homelab".to_string()]);
    assert!(store.resolve(SERVICE, &Registry).unwrap().scopes.is_empty());
}

fn assert_named_tenant_access(
    layer: &IsolationLayer,
    graph: &str,
    owner: Option<&str>,
    expected: bool,
) {
    assert_eq!(
        layer.check_access(
            "usr:alice",
            graph,
            GraphType::Tenant,
            owner,
            AccessLevel::Write
        ),
        expected,
        "unexpected tenant access for {graph}"
    );
}

fn check_encoded_tenant_role(slug: &str, role_id: &str) {
    let mut layer = seeded();
    let graph = format!("tenant__{slug}__default");
    issue_membership(&mut layer, "usr:alice", role_id).unwrap();
    refresh(&mut layer);
    assert_named_tenant_access(&layer, &graph, Some(slug), true);
    assert_named_tenant_access(
        &layer,
        &format!("tenant__{slug}-other__default"),
        Some(&format!("{slug}-other")),
        false,
    );
    assert_named_tenant_access(&layer, "tenant__acme__default", Some("acme"), false);
    let (policy, alice) = saved_principal(&layer, "usr:alice");
    assert!(alice.roles.contains(&format!("idm:{role_id}")));
    assert_exact_saved_tenant_grants(policy.identity_store(), role_id);
    apply(
        &mut layer,
        IdentityOp::Access(AccessOp::ChangeUserRole {
            request: UserRoleChange {
                principal_id: "usr:alice".to_string(),
                role_id: role_id.to_string(),
                change: BindingChange::Remove,
            },
        }),
        &stamp(IDENTITY_ADMIN_SCOPE),
    )
    .unwrap();
    refresh(&mut layer);
    assert_named_tenant_access(&layer, &graph, Some(slug), false);
    issue_membership(&mut layer, "usr:alice", role_id).unwrap();
    assert_named_tenant_access(&layer, &graph, Some(slug), true);
    apply(
        &mut layer,
        IdentityOp::Access(AccessOp::RemoveRole {
            request: ObjectRef {
                id: role_id.to_string(),
            },
        }),
        &stamp(IDENTITY_ADMIN_SCOPE),
    )
    .unwrap();
    refresh(&mut layer);
    assert_named_tenant_access(&layer, &graph, Some(slug), false);
}

#[test]
fn engine_tenant_names_outside_identity_id_syntax_remain_scoped_and_revocable() {
    for (slug, role_id) in [
        (
            "Acme".to_string(),
            "tenant-sha256:37036cd8f9746d335038eca92f8a73ae5f1bca4779a1e55e5812e37743b2f5bf",
        ),
        (
            "café".to_string(),
            "tenant-sha256:850f7dc43910ff890f8879c0ed26fe697c93a067ad93a7d50f466a7028a9bf4e",
        ),
        (
            "cafe\u{301}".to_string(),
            "tenant-sha256:81ef060bcd98adc7824eb5c1ada83c32491b16018e11e79f00ab9d09e04b015a",
        ),
        (
            "x".repeat(250),
            "tenant-sha256:086d4a1c293bde318dc1fec9a21b9d828ba7637bcbdc5cdb42662fd84b733e9f",
        ),
    ] {
        check_encoded_tenant_role(&slug, role_id);
    }
}

#[test]
fn hashed_tenant_namespace_cannot_alias_a_preserved_tenant_role() {
    const HASHED_ROLE: &str =
        "tenant-sha256:37036cd8f9746d335038eca92f8a73ae5f1bca4779a1e55e5812e37743b2f5bf";
    let mut layer = seeded();
    let ordinary_graph = format!("tenant__{HASHED_ROLE}__default");
    // The tenant `Acme` and the tenant literally named `tenant-sha256:…`
    // issue two distinct engine roles; neither aliases the other.
    issue_membership(&mut layer, "usr:alice", HASHED_ROLE).unwrap();
    issue_membership(&mut layer, "usr:alice", &format!("tenant:{HASHED_ROLE}")).unwrap();
    refresh(&mut layer);
    let roles = &layer.get_identity("usr:alice").unwrap().roles;
    assert!(roles.contains(&format!("idm:{HASHED_ROLE}")));
    assert!(roles.contains(&format!("idm:tenant:{HASHED_ROLE}")));
    apply(
        &mut layer,
        IdentityOp::Access(AccessOp::RemoveRole {
            request: ObjectRef {
                id: HASHED_ROLE.to_string(),
            },
        }),
        &stamp(IDENTITY_ADMIN_SCOPE),
    )
    .unwrap();
    refresh(&mut layer);
    assert_named_tenant_access(&layer, "tenant__Acme__default", Some("Acme"), false);
    assert_named_tenant_access(&layer, &ordinary_graph, Some(HASHED_ROLE), true);
}

/// MEDULLA-IDENTITY-R765.4 / MEDULLA-IDENTITY-R006: the membership issued
/// exactly the engine-issued authority — the commons Read exception — and
/// nothing else: no tenant pattern grant, no write, no second graph grant.
fn assert_exact_saved_tenant_grants(store: &IdentityStore, role_id: &str) {
    let saved_projection = store.rbac_projection();
    let held: Vec<_> = saved_projection
        .grants
        .iter()
        .filter(|grant| grant.role == format!("idm:{role_id}"))
        .collect();
    assert_eq!(
        held.len(),
        1,
        "the membership issued exactly the commons Read exception"
    );
    assert_eq!(
        held[0].resource,
        ResourceSelector::Graph("__commons__".to_string())
    );
    assert_eq!(held[0].action, RbacAction::Read);
    assert_eq!(held[0].effect, GrantEffect::Allow);
}

const STAGING_GRAPH: &str = "sample:0123456789abcdef:fedcba9876543210";

fn staging_access(
    layer: &IsolationLayer,
    principal: &str,
    graph: &str,
    level: AccessLevel,
) -> bool {
    layer.check_access(principal, graph, GraphType::Global, None, level)
}

// spec: MEDULLA-INGEST-WORKER-R002.14
#[test]
fn a_managed_principal_gets_exactly_its_staging_graph() {
    let mut layer = seeded();
    layer
        .provision_exact_graph_access(STAGING_GRAPH, "usr:alice")
        .unwrap();
    layer
        .provision_exact_graph_access(STAGING_GRAPH, "usr:alice")
        .unwrap();
    refresh(&mut layer);
    for level in [AccessLevel::Read, AccessLevel::Write] {
        assert!(staging_access(&layer, "usr:alice", STAGING_GRAPH, level));
        assert!(!staging_access(
            &layer,
            "usr:alice",
            "sample:0123456789abcdef:0000000000000000",
            level
        ));
    }
    // The grant is a store role, so it survives the projection and names no other graph.
    let (_, alice) = saved_principal(&layer, "usr:alice");
    assert_eq!(
        alice
            .roles
            .iter()
            .filter(|role| role.starts_with("idm:graph-sha256:"))
            .count(),
        1
    );
}
