use super::*;

impl IsolationLayer {
    #[cfg(feature = "security")]
    pub fn add_role(&mut self, role: medulla_identity_core_types::acl::Role) {
        let _ = self.try_add_role(role);
    }

    #[cfg(feature = "security")]
    pub fn try_add_role(
        &mut self,
        role: medulla_identity_core_types::acl::Role,
    ) -> Result<(), String> {
        let previous = self.rbac.clone();
        let previous_bootstrap = self.identity_bootstrap;
        self.rbac.add_role(role);
        self.identity_bootstrap = crate::rbac_persist::IdentityBootstrapState::Consumed;
        if let Err(error) = self.persist_state() {
            self.rbac = previous;
            self.identity_bootstrap = previous_bootstrap;
            return Err(error);
        }
        Ok(())
    }

    #[cfg(feature = "security")]
    pub fn remove_role(&mut self, name: &str) {
        let _ = self.try_remove_role(name);
    }

    #[cfg(feature = "security")]
    pub fn try_remove_role(&mut self, name: &str) -> Result<(), String> {
        let previous = self.rbac.clone();
        let previous_bootstrap = self.identity_bootstrap;
        self.rbac.remove_role(name);
        self.identity_bootstrap = crate::rbac_persist::IdentityBootstrapState::Consumed;
        if let Err(error) = self.persist_state() {
            self.rbac = previous;
            self.identity_bootstrap = previous_bootstrap;
            return Err(error);
        }
        Ok(())
    }

    #[cfg(feature = "security")]
    pub fn add_grant(&mut self, grant: medulla_identity_core_types::acl::Grant) {
        let _ = self.try_add_grant(grant);
    }

    #[cfg(feature = "security")]
    pub fn try_add_grant(
        &mut self,
        grant: medulla_identity_core_types::acl::Grant,
    ) -> Result<(), String> {
        let previous = self.rbac.clone();
        let previous_bootstrap = self.identity_bootstrap;
        self.rbac.add_grant(grant);
        self.identity_bootstrap = crate::rbac_persist::IdentityBootstrapState::Consumed;
        if let Err(error) = self.persist_state() {
            self.rbac = previous;
            self.identity_bootstrap = previous_bootstrap;
            return Err(error);
        }
        Ok(())
    }

    /// Let `principal` read and write exactly `graph`, an internal graph the engine created on its
    /// behalf whose name carries no tenant (MEDULLA-INGEST-WORKER-R002.14). A principal owned by the
    /// identity store gets an ordinary store role; any other gets an exact-graph role of the
    /// projected policy. Idempotent; the grant never covers another graph.
    #[cfg(feature = "security")]
    pub fn provision_exact_graph_access(
        &mut self,
        graph: &str,
        principal: &str,
    ) -> Result<(), String> {
        if self.rbac.identity_store().manages(principal) {
            let previous = (self.rbac.clone(), self.agents.clone());
            self.rbac
                .identity_store_mut()
                .provision_exact_graph_access(principal, graph)
                .map_err(|error| error.to_string())?;
            self.project_identity_store();
            if let Err(error) = self.persist_state() {
                (self.rbac, self.agents) = previous;
                return Err(error);
            }
            return Ok(());
        }
        let role = format!("graph-access:{graph}");
        for action in [
            medulla_identity_core_types::acl::RbacAction::Read,
            medulla_identity_core_types::acl::RbacAction::Write,
        ] {
            let grant = medulla_identity_core_types::acl::Grant {
                role: role.clone(),
                resource: medulla_identity_core_types::acl::ResourceSelector::Graph(
                    graph.to_string(),
                ),
                action,
                effect: medulla_identity_core_types::acl::GrantEffect::Allow,
            };
            if !self.rbac.grants().contains(&grant) {
                self.try_add_role(medulla_identity_core_types::acl::Role::new(role.clone()))?;
                self.try_add_grant(grant)?;
            }
        }
        let mut identity = self.agents.get(principal).cloned().unwrap_or_else(|| {
            medulla_identity_core_types::acl::AgentIdentity {
                agent_id: principal.to_string(),
                role: medulla_identity_core_types::acl::AgentRole::Agent,
                teams: Vec::new(),
                roles: Vec::new(),
            }
        });
        if !identity.roles.contains(&role) {
            identity.roles.push(role);
            self.try_register_agent(identity)?;
        }
        Ok(())
    }

    #[cfg(feature = "security")]
    pub fn remove_grant(&mut self, grant: &medulla_identity_core_types::acl::Grant) -> bool {
        self.try_remove_grant(grant).unwrap_or(false)
    }

    #[cfg(feature = "security")]
    pub fn try_remove_grant(
        &mut self,
        grant: &medulla_identity_core_types::acl::Grant,
    ) -> Result<bool, String> {
        let previous = self.rbac.clone();
        let previous_bootstrap = self.identity_bootstrap;
        let removed = self.rbac.remove_grant(grant);
        if removed {
            self.identity_bootstrap = crate::rbac_persist::IdentityBootstrapState::Consumed;
            if let Err(error) = self.persist_state() {
                self.rbac = previous;
                self.identity_bootstrap = previous_bootstrap;
                return Err(error);
            }
        }
        Ok(removed)
    }

    /// Record a resource grant (MEDULLA-IDENTITY-R704.1). The grant is validated first, then
    /// written to the policy image; a failed save restores the image.
    #[cfg(feature = "security")]
    pub fn try_grant_resource(
        &mut self,
        grant: medulla_identity_core_types::acl::ResourceGrant,
    ) -> Result<(), String> {
        grant.validate().map_err(|refusal| refusal.to_string())?;
        let previous = self.rbac.clone();
        let previous_bootstrap = self.identity_bootstrap;
        self.rbac.resource_grants_mut().insert(grant);
        self.identity_bootstrap = crate::rbac_persist::IdentityBootstrapState::Consumed;
        if let Err(error) = self.persist_state() {
            self.rbac = previous;
            self.identity_bootstrap = previous_bootstrap;
            return Err(error);
        }
        Ok(())
    }

    /// Remove a resource grant by id. `Ok(false)` when no grant had that id; nothing is
    /// written then.
    #[cfg(feature = "security")]
    pub fn try_revoke_resource(&mut self, grant_id: &str) -> Result<bool, String> {
        let previous = self.rbac.clone();
        let previous_bootstrap = self.identity_bootstrap;
        let removed = self.rbac.resource_grants_mut().remove(grant_id).is_some();
        if removed {
            self.identity_bootstrap = crate::rbac_persist::IdentityBootstrapState::Consumed;
            if let Err(error) = self.persist_state() {
                self.rbac = previous;
                self.identity_bootstrap = previous_bootstrap;
                return Err(error);
            }
        }
        Ok(removed)
    }

    /// The revision of the durable policy image this layer last read or wrote.
    #[cfg(feature = "security")]
    pub fn policy_revision(&self) -> u64 {
        self.persist_revision
    }
}

/// MEDULLA-IDENTITY-R765.4: per-graph grants exist only for the exceptions —
/// the tenant-tree shared links and the explicit elevations. Graph creation
/// provisions nothing, and the commons Read exception is issued with the
/// tenant membership role (MEDULLA-IDENTITY-R006).
#[cfg(all(test, feature = "security"))]
mod tests {
    use super::super::identity_store_tests::{apply, create_user, seeded, stamp};
    use super::*;
    use medulla_identity_core_types::acl::{GrantEffect, RbacAction, ResourceSelector};
    use medulla_identity_core_types::identity::{
        AccessOp, BindingChange, IdentityOp, UserRoleChange, IDENTITY_ADMIN_SCOPE,
    };

    fn issue_membership(layer: &mut IsolationLayer, principal: &str, role_id: &str) {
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
        .unwrap();
    }

    // spec: MEDULLA-IDENTITY-R765.4
    #[test]
    fn a_shared_parents_graph_is_readable_by_the_child_tenant_and_creation_grants_nothing() {
        let mut layer = seeded();
        // A parent-tenant member and a child-tenant member each hold their
        // engine tenant role; the only grant issuance is the commons Read
        // exception issued with each membership.
        issue_membership(&mut layer, "usr:alice", "tenant:parentco");
        let mut create = stamp(IDENTITY_ADMIN_SCOPE);
        create.minted_principal_id = Some("usr:carol".to_string());
        apply(&mut layer, create_user("carol", None), &create).unwrap();
        issue_membership(&mut layer, "usr:carol", "tenant:childco");

        // The creation of a tenant graph records the owning tenant in the
        // registry entry and writes nothing to the policy store: the only
        // grants the store holds are the two membership-issued commons Read
        // exceptions, and no tenant pattern grant exists anywhere.
        let grants = layer.rbac().grants();
        let tenant_grants: Vec<_> = grants
            .iter()
            .filter(|grant| grant.role.starts_with("idm:tenant:"))
            .collect();
        assert_eq!(
            tenant_grants.len(),
            2,
            "one commons Read exception per membership, nothing else"
        );
        assert!(tenant_grants.iter().all(|grant| grant.resource
            == ResourceSelector::Graph("__commons__".to_string())
            && grant.action == RbacAction::Read
            && grant.effect == GrantEffect::Allow));
        assert!(
            !grants
                .iter()
                .any(|grant| matches!(grant.resource, ResourceSelector::Pattern(_))),
            "creation-time tenant pattern grants are gone"
        );

        // The parent shares its graph with the child tenant: the exception
        // grant writer records the exact grant for the child member.
        let parent_graph = "tenant__parentco__default";
        layer
            .provision_exact_graph_access(parent_graph, "usr:carol")
            .unwrap();

        // The parent's own member reads the parent's graph through its role
        // (MEDULLA-IDENTITY-R765.3); the child member holds no role in the
        // owning tenant and reads through the exception grant alone.
        assert!(layer.check_access(
            "usr:alice",
            parent_graph,
            GraphType::Tenant,
            Some("parentco"),
            AccessLevel::Read
        ));
        assert!(layer.check_access(
            "usr:carol",
            parent_graph,
            GraphType::Tenant,
            Some("parentco"),
            AccessLevel::Read
        ));

        // A stranger — no role in the owning tenant, no exception grant — is
        // refused.
        assert!(!layer.check_access(
            "usr:stranger",
            parent_graph,
            GraphType::Tenant,
            Some("parentco"),
            AccessLevel::Read
        ));
    }
}
