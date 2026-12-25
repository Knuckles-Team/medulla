//! Explicit sharing of an owner-scoped foreign source through RBAC grants
//! (CONCEPT:MEDULLA-KG.query.query-federation, EH-378).
//!
//! A registered foreign source belongs to its owner (tenant+principal, EH-373) and only
//! the owner may use it by its plain name. Sharing reuses the engine's existing RBAC
//! grant mechanism, the same pattern ConnectorPack uses for `pack-projection:<graph>`:
//!
//! * registration provisions ONE engine-owned role per source,
//!   `foreign-source-use:<owner agent>|<name>`, holding exactly one grant — `Read` on the
//!   reserved resource `foreign-source:<owner agent>|<name>`. The role is assigned to
//!   nobody; the registering principal needs no grant (ownership is its use right).
//! * the owner shares the source with a principal: one the identity store owns gets a store
//!   role with the same exact grant, any other the role above. A withdrawal takes it back. The
//!   registry is rebuilt per request, so a withdrawal takes effect on the next query.
//! * a source that is removed takes its shares with it.
//! * a grantee addresses a shared source by its qualified name `<owner agent>/<name>`, so
//!   two owners' same-named sources never collide and a grantee's own plain names are
//!   never shadowed.
//!
//! Only an EXACT grant on the reserved resource counts. A wildcard or `All` grant (for
//! example a broad reader role) never conveys use of a credential-bearing source, and a
//! same-specificity `Deny` still wins. Without a grant a shared name resolves exactly
//! like an unregistered name, so the refusal reveals nothing.

use medulla_isolation::isolation::IsolationLayer;

/// The name a grantee uses for `owner_agent`'s source `name`.
pub fn shared_name(owner_agent: &str, name: &str) -> String {
    format!("{owner_agent}/{name}")
}

/// The owner and the name as one key that no other pair has: the bar stands between the two and
/// nowhere else. A key holds no slash, which every grant of an earlier version has between owner
/// and name, so such a grant names no source.
fn source_key(owner_agent: &str, name: &str) -> String {
    let part = |text: &str| {
        text.replace('%', "%25")
            .replace('|', "%7C")
            .replace('/', "%2F")
    };
    format!("{}|{}", part(owner_agent), part(name))
}

/// The reserved RBAC resource a share grant names. Its prefix is reserved in graph-name
/// validation (`registry::validate_graph_name`), so no graph can ever carry this name
/// and a graph grant can never convey use of a source.
pub fn share_resource(owner_agent: &str, name: &str) -> String {
    format!(
        "{}{}",
        medulla_core::registry::FOREIGN_SOURCE_RESOURCE_PREFIX,
        source_key(owner_agent, name)
    )
}

/// The engine-provisioned role that conveys use of `owner_agent`'s source `name`.
pub fn share_role(owner_agent: &str, name: &str) -> String {
    format!("foreign-source-use:{}", source_key(owner_agent, name))
}

#[cfg(feature = "security")]
fn share_grant(owner_agent: &str, name: &str) -> medulla_identity_core_types::acl::Grant {
    medulla_identity_core_types::acl::Grant {
        role: share_role(owner_agent, name),
        resource: medulla_identity_core_types::acl::ResourceSelector::Graph(share_resource(
            owner_agent,
            name,
        )),
        action: medulla_identity_core_types::acl::RbacAction::Read,
        effect: medulla_identity_core_types::acl::GrantEffect::Allow,
    }
}

/// Provision the share role + its single exact grant for a newly registered source.
/// Idempotent. Assigns the role to nobody. Never touches a policy still awaiting its
/// System bootstrap (registering a role there would consume the bootstrap).
#[cfg(feature = "security")]
pub fn provision_share_role(
    isolation: &mut IsolationLayer,
    owner_agent: &str,
    name: &str,
) -> Result<(), String> {
    if isolation.identity_bootstrap_pending() {
        return Err(
            "FOREIGN_SOURCE_POLICY_UNBOOTSTRAPPED: the identity policy awaits its System \
             bootstrap; foreign sources are registered after it"
                .to_string(),
        );
    }
    let grant = share_grant(owner_agent, name);
    if isolation.rbac().grants().contains(&grant) {
        return Ok(());
    }
    isolation.try_add_role(medulla_identity_core_types::acl::Role::new(share_role(
        owner_agent,
        name,
    )))?;
    isolation.try_add_grant(grant)
}

#[cfg(not(feature = "security"))]
pub fn provision_share_role(
    _isolation: &mut IsolationLayer,
    _owner_agent: &str,
    _name: &str,
) -> Result<(), String> {
    Ok(())
}

/// Who changes the shares of a source, for the audit entry.
#[derive(Debug, Clone)]
pub struct ShareActor<'a> {
    pub principal: &'a str,
    pub now_ms: u64,
    pub tenant: Option<String>,
}

#[cfg(feature = "security")]
impl<'a> ShareActor<'a> {
    fn audited(self) -> medulla_isolation::isolation::AuditActor<'a> {
        medulla_isolation::isolation::AuditActor {
            principal: self.principal,
            now_ms: self.now_ms,
            tenant: self.tenant,
        }
    }
}

/// The one place that names a source for the policy: its audit name, its role, its resource.
#[cfg(feature = "security")]
fn with_shared<T>(
    owner_agent: &str,
    name: &str,
    change: impl FnOnce(medulla_isolation::isolation::source_share::SharedSource<'_>) -> T,
) -> T {
    change(medulla_isolation::isolation::source_share::SharedSource {
        name: &shared_name(owner_agent, name),
        role: &share_role(owner_agent, name),
        resource: &share_resource(owner_agent, name),
    })
}

/// Share `owner_agent`'s source `name` with each grantee (MEDULLA-UNIFIED-DATA-PLANE-R765), in
/// one durable write. Idempotent. A grantee that is not registered refuses the whole share.
#[cfg(feature = "security")]
pub fn share_source(
    isolation: &mut IsolationLayer,
    owner_agent: &str,
    name: &str,
    grantees: &[String],
    actor: ShareActor<'_>,
) -> Result<(), String> {
    provision_share_role(isolation, owner_agent, name)?;
    with_shared(owner_agent, name, |source| {
        isolation.try_share_source(source, grantees, actor.audited())
    })
}

/// Withdraw `owner_agent`'s source `name` from each grantee (MEDULLA-UNIFIED-DATA-PLANE-R765),
/// in one durable write. The next read of the source by that grantee refuses as an unregistered
/// name.
#[cfg(feature = "security")]
pub fn unshare_source(
    isolation: &mut IsolationLayer,
    owner_agent: &str,
    name: &str,
    grantees: &[String],
    actor: ShareActor<'_>,
) -> Result<(), String> {
    with_shared(owner_agent, name, |source| {
        isolation.try_unshare_source(source, grantees, actor.audited())
    })
}

/// End every share of `owner_agent`'s source `name`, which is removed
/// (MEDULLA-UNIFIED-DATA-PLANE-R769): a later source of that name starts without grantees.
#[cfg(feature = "security")]
pub fn end_shares(
    isolation: &mut IsolationLayer,
    owner_agent: &str,
    name: &str,
    actor: ShareActor<'_>,
) -> Result<(), String> {
    with_shared(owner_agent, name, |source| {
        isolation
            .try_end_source_shares(source, actor.audited())
            .map(|_| ())
    })
}

#[cfg(not(feature = "security"))]
pub fn share_source(
    _isolation: &mut IsolationLayer,
    _owner_agent: &str,
    _name: &str,
    _grantees: &[String],
    _actor: ShareActor<'_>,
) -> Result<(), String> {
    Ok(())
}

#[cfg(not(feature = "security"))]
pub fn unshare_source(
    _isolation: &mut IsolationLayer,
    _owner_agent: &str,
    _name: &str,
    _grantees: &[String],
    _actor: ShareActor<'_>,
) -> Result<(), String> {
    Ok(())
}

#[cfg(not(feature = "security"))]
pub fn end_shares(
    _isolation: &mut IsolationLayer,
    _owner_agent: &str,
    _name: &str,
    _actor: ShareActor<'_>,
) -> Result<(), String> {
    Ok(())
}

/// May `caller_agent` use the shared source behind `resource`? Only an exact `Read`
/// allow grant on `resource`, held through the caller's (expanded) roles, counts, whether the
/// role is the policy's or one of the identity store, and
/// the RBAC evaluator must still allow it (a same-specificity deny wins).
#[cfg(feature = "security")]
pub fn may_use_shared(isolation: &IsolationLayer, caller_agent: &str, resource: &str) -> bool {
    let Some(identity) = isolation.get_identity(caller_agent) else {
        return false;
    };
    let policy = isolation.rbac();
    let roles = policy.expand_roles(&identity.roles);
    let exact = medulla_identity_core_types::acl::ResourceSelector::Graph(resource.to_string());
    let granted = policy.grants().iter().any(|grant| {
        grant.resource == exact
            && grant.action == medulla_identity_core_types::acl::RbacAction::Read
            && grant.effect == medulla_identity_core_types::acl::GrantEffect::Allow
            && roles.contains(&grant.role)
    });
    granted
        && policy.is_allowed(
            &identity.roles,
            &medulla_identity_core_types::acl::ResourceContext::graph(resource),
            medulla_identity_core_types::acl::RbacAction::Read,
        )
}

#[cfg(not(feature = "security"))]
pub fn may_use_shared(_isolation: &IsolationLayer, _caller_agent: &str, _resource: &str) -> bool {
    false
}

#[cfg(all(test, feature = "security"))]
mod tests {
    //! EH-378 grant / use / revoke at the catalog chokepoint. The served proof lives in
    //! `medulla_server::tests::foreign_tenancy::shared_source_needs_an_explicit_grant`.
    use super::*;
    use crate::api::query_txn::foreign_catalog::ForeignSourceCatalog;
    use medulla_identity_core_types::acl::AgentIdentity;
    use medulla_identity_core_types::acl::AgentRole;
    use medulla_query_types::wire::ForeignSourceSpec;
    use medulla_server_api_knob_config::carrier::CarrierAuthority;

    fn carrier(agent: &str) -> CarrierAuthority {
        CarrierAuthority::verified_for_test(agent)
    }

    fn spec() -> ForeignSourceSpec {
        ForeignSourceSpec::HttpJson {
            url: "http://a.invalid/".into(),
            json_path: "data".into(),
            field_map: medulla_query_types::wire::HttpFieldMap {
                id: "id".into(),
                score: None,
                columns: Default::default(),
            },
        }
    }

    fn set_roles(isolation: &mut IsolationLayer, agent: &str, roles: Vec<String>) {
        isolation
            .try_register_agent(AgentIdentity {
                agent_id: agent.into(),
                role: AgentRole::Agent,
                teams: Vec::new(),
                roles,
            })
            .expect("register test identity");
    }

    /// Does `agent`'s registry resolve `name`? (Also returns its cache salt.)
    fn resolves(
        catalog: &ForeignSourceCatalog,
        isolation: &IsolationLayer,
        agent: &str,
        name: &str,
    ) -> (bool, String) {
        let scoped = catalog.registry_for(&carrier(agent), isolation);
        let found = scoped.registry().get(name).is_some();
        (found, scoped.cache_salt().to_string())
    }

    // spec: MEDULLA-UNIFIED-DATA-PLANE-R765
    #[test]
    fn every_owner_and_name_has_a_grant_of_its_own() {
        let texts = [
            "",
            "a",
            "b",
            "a/b",
            "/",
            "a/",
            "/a",
            "a|b",
            "|",
            "a|",
            "|a",
            "%",
            "a%2Fb",
            "a%7Cb",
            "%2F",
            "%7C",
            "%252F",
            "a%252Fb",
            "usr:person-1",
            "a b",
            "A",
            "\u{e4}",
        ];
        let pairs = || {
            texts
                .iter()
                .flat_map(|owner| texts.map(|name| (*owner, name)))
        };
        let resources: std::collections::BTreeSet<_> = pairs()
            .map(|(owner, name)| share_resource(owner, name))
            .collect();
        let roles: std::collections::BTreeSet<_> = pairs()
            .map(|(owner, name)| share_role(owner, name))
            .collect();
        assert_eq!(resources.len(), texts.len() * texts.len());
        assert_eq!(roles.len(), resources.len());
        for (owner, name) in pairs() {
            let earlier = format!("foreign-source:{owner}/{name}");
            assert!(!resources.contains(&earlier), "{earlier}");
        }
    }

    /// A role and a grant as an earlier version stored them give no use of any source.
    // spec: MEDULLA-UNIFIED-DATA-PLANE-R765
    #[test]
    fn a_grant_under_the_earlier_name_gives_nothing() {
        let mut isolation = IsolationLayer::new();
        let role = "foreign-source-use:agent-a/src".to_string();
        isolation
            .try_add_role(medulla_identity_core_types::acl::Role::new(role.clone()))
            .unwrap();
        isolation
            .try_add_grant(medulla_identity_core_types::acl::Grant {
                role: role.clone(),
                resource: medulla_identity_core_types::acl::ResourceSelector::Graph(
                    "foreign-source:agent-a/src".to_string(),
                ),
                action: medulla_identity_core_types::acl::RbacAction::Read,
                effect: medulla_identity_core_types::acl::GrantEffect::Allow,
            })
            .unwrap();
        set_roles(&mut isolation, "agent-b", vec![role]);
        for (owner, name) in [("agent-a", "src"), ("agent", "a/src"), ("agent-a/src", "")] {
            let resource = share_resource(owner, name);
            assert!(
                !may_use_shared(&isolation, "agent-b", &resource),
                "{resource}"
            );
        }
    }

    // spec: MEDULLA-FEDERATED-QUERY-R014
    #[test]
    fn a_shared_source_needs_an_exact_grant_and_revocation_stops_use() {
        let mut isolation = medulla_server_api::state::ServerState::test_isolation("share-admin");
        let catalog = ForeignSourceCatalog::default();
        catalog
            .register(
                &carrier("agent-a"),
                "src".into(),
                spec(),
                medulla_catalog_source_types::consolidation_isolation::SourceQuota {
                    max_concurrent: 8,
                    max_rows: 250_000,
                    max_wall_ms: 60_000,
                },
                None,
            )
            .expect("registering the shared source succeeds");
        provision_share_role(&mut isolation, "agent-a", "src").unwrap();
        provision_share_role(&mut isolation, "agent-a", "src").unwrap();
        set_roles(&mut isolation, "agent-b", Vec::new());
        let qualified = shared_name("agent-a", "src");
        assert!(
            resolves(&catalog, &isolation, "agent-a", "src").0,
            "owner uses its own"
        );

        // No grant: not found under either name.
        let (found, before) = resolves(&catalog, &isolation, "agent-b", &qualified);
        assert!(!found && !resolves(&catalog, &isolation, "agent-b", "src").0);

        // A broad wildcard reader role never conveys use of a credential.
        isolation
            .try_add_role(medulla_identity_core_types::acl::Role::new("reader"))
            .unwrap();
        isolation
            .try_add_grant(medulla_identity_core_types::acl::Grant {
                role: "reader".into(),
                resource: medulla_identity_core_types::acl::ResourceSelector::All,
                action: medulla_identity_core_types::acl::RbacAction::Read,
                effect: medulla_identity_core_types::acl::GrantEffect::Allow,
            })
            .unwrap();
        set_roles(&mut isolation, "agent-b", vec!["reader".into()]);
        assert!(!resolves(&catalog, &isolation, "agent-b", &qualified).0);

        // Grant: the engine-provisioned role makes the qualified name resolve.
        set_roles(
            &mut isolation,
            "agent-b",
            vec![share_role("agent-a", "src")],
        );
        let (found, granted) = resolves(&catalog, &isolation, "agent-b", &qualified);
        assert!(found, "granted principal uses the shared source");
        assert_ne!(before, granted, "a grant changes the result-cache salt");
        assert!(
            !resolves(&catalog, &isolation, "agent-b", "src").0,
            "only qualified"
        );

        // Revoke: removing the role stops use on the very next resolution.
        set_roles(&mut isolation, "agent-b", Vec::new());
        let (found, revoked) = resolves(&catalog, &isolation, "agent-b", &qualified);
        assert!(!found, "revocation stops use");
        assert_eq!(before, revoked);
    }

    /// The carrier of `agent` acting for the one principal `service`.
    fn agent_of_service(agent: &str) -> CarrierAuthority {
        use medulla_server_api_knob_config::authority_context::VerifiedRequestContext;
        CarrierAuthority::from_verified(&VerifiedRequestContext::from_verified_claims(
            medulla_identity_core_types::acl::RequestContextClaims {
                principal: "principal:service".into(),
                tenant: "tenant-shared".into(),
                agent_id: agent.into(),
                audience: "medulla".into(),
                policy_version: "policy-test".into(),
                ..Default::default()
            },
            format!("test:{agent}"),
        ))
        .expect("verified carrier")
    }

    // spec: MEDULLA-FEDERATED-QUERY-R091.3
    #[test]
    fn a_plan_replay_never_reaches_a_source_shared_with_another_agent_of_the_principal() {
        let mut isolation = medulla_server_api::state::ServerState::test_isolation("share-admin");
        let catalog = ForeignSourceCatalog::default();
        let register = |owner: &CarrierAuthority, name: &str| {
            catalog
                .register(
                    owner,
                    name.into(),
                    spec(),
                    medulla_catalog_source_types::consolidation_isolation::SourceQuota {
                        max_concurrent: 8,
                        max_rows: 250_000,
                        max_wall_ms: 60_000,
                    },
                    None,
                )
                .expect("registering a source succeeds");
        };
        register(&carrier("agent-a"), "src");
        provision_share_role(&mut isolation, "agent-a", "src").unwrap();
        let (granted, other) = (agent_of_service("agent-b"), agent_of_service("agent-c"));
        assert_eq!(granted.owner_scope(), other.owner_scope());
        // The granted agent registers a source, so the principal's only entry is that agent's.
        register(&granted, "own");
        set_roles(
            &mut isolation,
            "agent-b",
            vec![share_role("agent-a", "src")],
        );
        set_roles(&mut isolation, "agent-c", Vec::new());

        let shared = shared_name("agent-a", "src");
        let replays = |isolation: &IsolationLayer, agent: &CarrierAuthority| {
            let served = catalog.registry_for(agent, isolation);
            catalog
                .registry_of_plan_owner(served.plan_owner(), isolation)
                .is_some_and(|replay| replay.registry().get(&shared).is_some())
        };
        assert!(
            replays(&isolation, &granted),
            "the granted agent replays it"
        );
        assert!(
            !replays(&isolation, &other),
            "another agent of the principal never reaches it"
        );
        // A revocation stops the granted agent's replays too.
        set_roles(&mut isolation, "agent-b", Vec::new());
        assert!(!replays(&isolation, &granted));
    }
}
