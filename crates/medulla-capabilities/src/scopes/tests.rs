use super::*;
use medulla_protocol_types::protocol::Method;

/// Actions an op decides at run time (op-level `authz_action`s and the
/// request boundary's controller scopes) on top of the ledger rows.
const OP_LEVEL_ACTIONS: &[&str] = &[
    "admin:connector-pack",
    "admin:decision-log",
    "admin:fleet-catalog",
    "admin:model-policy-register",
    "admin:policy-capability",
    "admin:policy-evaluation-write",
    "admin:training-run-write",
    "agent:claim-read",
    "agent:component-read",
    "agent:decision-evaluate",
    "agent:decision-read",
    "agent:feature-ledger-read",
    "agent:graph-read",
    "agent:library-read",
    "agent:pack-read",
    "agent:template-read",
    "capacity:admin",
    "capacity:lease",
    "capacity:read",
    "capacity:throttle",
    "connector:catalog-attest",
    "connector:write-back-read",
    "identity:admin",
    "identity:authenticate",
    "identity:provision",
    "identity:read",
    "identity:self",
    "kg:admin",
    "modality:read",
    "rbac:approve-elevation",
    "rbac:elevation",
    "rbac:elevation-read",
    "semantic:binding-read",
    "semantic:source-admit",
    "semantic:stage-claim",
    "semantic:stage-complete",
    "semantic:stage-read",
];

// spec: MEDULLA-IDENTITY-R004
#[test]
fn the_registry_is_strictly_sorted_so_lookup_is_exact() {
    for pair in SCOPES.windows(2) {
        assert!(
            pair[0].scope < pair[1].scope,
            "{} !< {}",
            pair[0].scope,
            pair[1].scope
        );
    }
}

// spec: MEDULLA-IDENTITY-R004
#[test]
fn every_authorized_action_is_registered() {
    let mut missing: Vec<String> = crate::method_policy_entries()
        .map(|(_, policy, _)| policy.authz_action)
        .chain(OP_LEVEL_ACTIONS.iter().copied())
        .filter(|action| scope_entry(action).is_none())
        .map(str::to_string)
        .collect();
    missing.sort();
    missing.dedup();
    assert!(missing.is_empty(), "unregistered scopes: {missing:?}");
}

// spec: MEDULLA-IDENTITY-R004
// spec: MEDULLA-IDENTITY-R007
#[test]
fn the_rot_check_catches_an_unregistered_scope() {
    assert!(scope_entry("made:up").is_none());
    assert!(ScopeRegistry.class_of("made:up").is_none());
    assert_eq!(ScopeRegistry.class_of("kg:read"), Some(ScopeClass::User));
}

// spec: MEDULLA-DECISION-ENGINE-R801.3
#[test]
fn usage_domain_registers_read_and_service_only_write_scopes() {
    use medulla_identity_core_types::identity::UserKind;
    let read = scope_entry("usage:read").expect("usage read scope");
    assert_eq!(read.class, ScopeClass::User);
    assert_eq!(read.owner, "graph-os");
    let write = scope_entry("usage:write").expect("usage write scope");
    assert_eq!(write.class, ScopeClass::ServiceOnly);
    assert_eq!(write.owner, "engine");
    // A service-only write is never reachable by a human.
    assert!(!write.class.allows_kind(UserKind::Human));
    assert!(write.class.allows_kind(UserKind::Service));
}

// spec: MEDULLA-IDENTITY-R004
#[test]
fn foreign_column_reads_register_their_existing_action() {
    let entry = scope_entry("federation:read").expect("declared read action");
    assert_eq!(entry.class, ScopeClass::User);
    assert_eq!(entry.owner, "engine");
    assert_eq!(
        ScopeRegistry.class_of("federation:admin"),
        Some(ScopeClass::Admin)
    );
    assert_eq!(ScopeRegistry.class_of("federation:*"), None);
}

#[test]
fn every_approver_scope_has_exactly_its_built_in_group() {
    for entry in SCOPES {
        let group = ScopeRegistry.approver_group_of(entry.scope);
        assert_eq!(
            entry.class == ScopeClass::Approver,
            group.is_some(),
            "{}",
            entry.scope
        );
    }
    for (scope, _) in APPROVER_GROUPS {
        assert_eq!(ScopeRegistry.class_of(scope), Some(ScopeClass::Approver));
    }
    let built_in = [
        medulla_identity_core_types::identity::ELEVATION_APPROVERS_GROUP,
        medulla_identity_core_types::identity::LIVE_ORDER_APPROVERS_GROUP,
        medulla_identity_core_types::identity::SCHEMA_APPROVERS_GROUP,
        medulla_identity_core_types::identity::SOURCE_AUTHORITY_APPROVERS_GROUP,
        "action-approvers",
    ];
    for (_, group) in APPROVER_GROUPS {
        assert!(
            built_in.contains(group),
            "{group} is not an identity-store built-in"
        );
    }
    for scope in ["approvals:read", "approvals:decide"] {
        assert_eq!(ScopeRegistry.class_of(scope), Some(ScopeClass::Approver));
        assert_eq!(
            ScopeRegistry.approver_group_of(scope),
            Some("action-approvers")
        );
    }
}

/// GRAPHOS identity-access (R002, R020): GraphOS's `project_domain_scopes`
/// (graph-os commit 51bf4fd511) requires these exact classes and owners from
/// the EG contract, or it fails API registry construction. Pin them here so a
/// future reclassification is caught at the source, not at GraphOS startup.
// spec: MEDULLA-IDENTITY-R004
// spec: MEDULLA-IDENTITY-R007
#[test]
fn graph_os_scope_classes_and_owners_match_the_api_contract() {
    for (scope, class, owner) in [
        ("finance:read", ScopeClass::Domain, "finance"),
        ("fleet:read", ScopeClass::User, "graph-os"),
        ("fleet:control", ScopeClass::Admin, "graph-os"),
        ("loops:read", ScopeClass::User, "graph-os"),
        ("loops:control", ScopeClass::Admin, "graph-os"),
        ("ops:read", ScopeClass::Admin, "graph-os"),
        ("ops:admin", ScopeClass::Admin, "graph-os"),
        ("mcp:discover", ScopeClass::User, "graph-os"),
        ("mcp:delegate", ScopeClass::User, "graph-os"),
        ("mcp:admin", ScopeClass::Admin, "graph-os"),
        ("approvals:read", ScopeClass::Approver, "graph-os"),
        ("approvals:decide", ScopeClass::Approver, "graph-os"),
        // MEDULLA-IDENTITY-R723: the workstream operations of the door.
        ("workstream:read", ScopeClass::User, "graph-os"),
        ("workstream:write", ScopeClass::User, "graph-os"),
        // MEDULLA-IDENTITY-R743: the webhook subscription operations of the door.
        ("webhook:manage", ScopeClass::Domain, "graph-os"),
    ] {
        let entry = scope_entry(scope).expect("GraphOS API scope is registered");
        assert_eq!(entry.class, class, "{scope}");
        assert_eq!(entry.owner, owner, "{scope}");
    }
}

#[test]
fn the_rulings_hold_in_the_registry() {
    for infrastructure in [
        "broker:publish",
        "timeseries:write",
        "compute:finance",
        "capacity:throttle",
        "security:check",
    ] {
        assert_eq!(
            ScopeRegistry.class_of(infrastructure),
            Some(ScopeClass::ServiceOnly),
            "{infrastructure}"
        );
    }
    for domain in [
        "finance:alerts",
        "finance:track",
        "finance:backfill",
        "finance:propose-order",
    ] {
        assert_eq!(
            ScopeRegistry.class_of(domain),
            Some(ScopeClass::Domain),
            "{domain}"
        );
    }
    for admin in ["kg:admin", "webui:admin", "identity:admin", "finance:admin"] {
        assert_eq!(
            ScopeRegistry.class_of(admin),
            Some(ScopeClass::Admin),
            "{admin}"
        );
    }
}

// spec: MEDULLA-IDENTITY-R004
#[test]
fn graph_os_curated_scopes_preserve_principal_and_key_boundaries() {
    use medulla_identity_core_types::identity::UserKind;
    for scope in [
        "decide:commit",
        "policy:read",
        "security:read",
        "swarm:read",
        "telemetry:read",
        "usage:read",
    ] {
        let entry = scope_entry(scope).expect("curated GraphOS scope");
        let service_only = scope == "decide:commit";
        assert_eq!(entry.owner, "graph-os");
        assert_eq!(
            entry.class,
            if service_only {
                ScopeClass::ServiceOnly
            } else {
                ScopeClass::User
            }
        );
        assert_eq!(entry.class.allows_kind(UserKind::Human), !service_only);
        assert!(entry.class.allows_kind(UserKind::Service));
        assert!(entry.class.allows_api_key());
        assert_eq!(ScopeRegistry.approver_group_of(scope), None);
        let wildcard = format!("{}:*", scope.split(':').next().unwrap());
        assert_eq!(ScopeRegistry.class_of(&wildcard), None);
    }
}

/// The web interface scopes: chat history, workspace files and user-class
/// reads of blast radius and the cached cluster hierarchy. The refresh and
/// every other graph algorithm stay service-only.
// spec: MEDULLA-IDENTITY-R004.1
#[test]
fn web_interface_scopes_are_user_class_and_bind_the_compute_reads() {
    for (scope, owner) in [
        ("chats:own", "graph-os"),
        ("workspace:read", "graph-os"),
        ("workspace:write", "graph-os"),
        ("compute:graph-read", "engine"),
    ] {
        let entry = scope_entry(scope).expect("web interface scope is registered");
        assert_eq!(entry.class, ScopeClass::User, "{scope}");
        assert_eq!(entry.owner, owner, "{scope}");
    }
    let action = |method: &str| {
        crate::method_policy_entries()
            .find(|(name, _, _)| *name == method)
            .map(|(_, policy, _)| policy.authz_action)
            .expect("method is declared")
    };
    for method in [
        "GetBlastRadius",
        "ClusterHierarchyClusters",
        "ClusterHierarchyExpand",
    ] {
        assert_eq!(action(method), "compute:graph-read", "{method}");
    }
    for method in [
        "ClusterHierarchyRefresh",
        "PageRank",
        "GetShortestPath",
        "CommunityDetection",
    ] {
        assert_eq!(action(method), "compute:graph-algo", "{method}");
    }
}

/// The three visualizer algorithms pick their scope by request shape: with `node_ids` they are
/// bounded, visibility-limited reads (`compute:graph-read`); without it they run on the whole
/// visible graph and stay `compute:graph-algo`.
// spec: MEDULLA-FEDERATED-QUERY-R743.7
#[test]
fn a_graph_algorithm_scope_is_chosen_by_whether_the_request_names_node_ids() {
    let ids = || Some(vec!["a".to_string()]);
    let scoped = [
        Method::PageRank {
            damping: 0.85,
            iterations: 20,
            node_ids: ids(),
        },
        Method::GetShortestPath {
            source_id: "a".into(),
            target_id: "b".into(),
            node_ids: ids(),
        },
        Method::CommunityDetection {
            resolution: 1.0,
            node_ids: ids(),
        },
        // `Some([])` is a scope of nothing, still a scoped call.
        Method::PageRank {
            damping: 0.85,
            iterations: 20,
            node_ids: Some(Vec::new()),
        },
    ];
    for method in &scoped {
        assert_eq!(
            crate::policy(method).authz_action,
            "compute:graph-read",
            "{method:?}"
        );
    }
    let whole_graph = [
        Method::PageRank {
            damping: 0.85,
            iterations: 20,
            node_ids: None,
        },
        Method::GetShortestPath {
            source_id: "a".into(),
            target_id: "b".into(),
            node_ids: None,
        },
        Method::CommunityDetection {
            resolution: 1.0,
            node_ids: None,
        },
    ];
    for method in &whole_graph {
        assert_eq!(
            crate::policy(method).authz_action,
            "compute:graph-algo",
            "{method:?}"
        );
    }
    // Only the scope moves: the method stays a non-mutating read.
    assert!(scoped.iter().all(|m| !crate::policy(m).mutates));
}

// spec: MEDULLA-IDENTITY-R744
#[test]
fn acting_under_a_delegation_is_a_service_only_scope_a_human_never_holds() {
    use medulla_identity_core_types::identity::UserKind;
    let entry = scope_entry("identity:delegate").expect("delegation host scope");
    assert_eq!(entry.class, ScopeClass::ServiceOnly);
    assert_eq!(entry.owner, "engine");
    assert!(!entry.class.allows_kind(UserKind::Human));
    assert!(entry.class.allows_kind(UserKind::Service));
}

/// A word in the name of a right that decides, approves or lets somebody act for another.
const DECIDES: [&str; 6] = [
    "approve",
    "decide",
    "certify",
    "delegate",
    "elevation",
    "payment",
];

// spec: MEDULLA-IDENTITY-R760.36
#[test]
fn no_right_to_decide_is_held_by_an_aggregate_scope() {
    // Reads, and the writers of a proposal or of the decision engine: they decide for nobody.
    const HARMLESS: [&str; 3] = ["query:decide", "decide:commit", "rbac:elevation-read"];
    let held: Vec<&str> = SCOPES
        .iter()
        .filter(|entry| entry.covered_by == Coverage::Kg)
        .filter(|entry| {
            matches!(entry.class, ScopeClass::Approver | ScopeClass::Admin)
                || DECIDES.iter().any(|word| entry.scope.contains(word))
        })
        .map(|entry| entry.scope)
        .filter(|scope| !HARMLESS.contains(scope))
        .collect();
    assert!(held.is_empty(), "kg:write holds {held:?}");
    for (scope, covered_by) in [
        ("finance:approve-live-order", Coverage::Nothing),
        ("identity:delegate", Coverage::Nothing),
        ("made:up", Coverage::Nothing),
        ("stewardship:write", Coverage::Admin),
        ("approvals:decide", Coverage::Admin),
        ("source:read", Coverage::Admin),
        ("runs:control", Coverage::Admin),
        ("audit:operator", Coverage::Admin),
        ("service:read", Coverage::Admin),
        ("worker:register", Coverage::KgWrite),
        ("udf:exec", Coverage::KgWrite),
        ("node:write", Coverage::Kg),
    ] {
        assert_eq!(super::covered_by(scope), covered_by, "{scope}");
    }
}
