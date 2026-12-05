use super::*;

/// The shared commons graph. Every tenant role reads it (MEDULLA-IDENTITY-R006).
#[cfg(feature = "security")]
const COMMONS_GRAPH: &str = "__commons__";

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

    /// Provision the one tenant role and its read/write graph-pattern grants.
    /// The role also reads the shared commons graph (MEDULLA-IDENTITY-R006). It never writes it.
    #[cfg(feature = "security")]
    pub fn provision_tenant_graph_access(
        &mut self,
        graph_name: &str,
        creator_agent_id: Option<&str>,
    ) -> Result<(), String> {
        let Some(tenant_slug) = tenant_slug_from_graph_name(graph_name) else {
            return Ok(());
        };
        if let Some(principal) =
            creator_agent_id.filter(|id| self.rbac.identity_store().manages(id))
        {
            return self.provision_managed_tenant_access(principal, &tenant_slug);
        }
        self.provision_unmanaged_tenant_access(&tenant_slug, creator_agent_id)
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

    /// Update the owning store and its projection in one rollback boundary.
    #[cfg(feature = "security")]
    fn provision_managed_tenant_access(
        &mut self,
        principal: &str,
        tenant_slug: &str,
    ) -> Result<(), String> {
        let previous = (self.rbac.clone(), self.agents.clone());
        self.rbac
            .identity_store_mut()
            .provision_tenant_graph_access(principal, tenant_slug)
            .map_err(|error| error.to_string())?;
        self.project_identity_store();
        if let Err(error) = self.persist_state() {
            (self.rbac, self.agents) = previous;
            return Err(error);
        }
        Ok(())
    }

    /// Preserve the existing provisioning route for non-store identities.
    #[cfg(feature = "security")]
    fn provision_unmanaged_tenant_access(
        &mut self,
        tenant_slug: &str,
        creator_agent_id: Option<&str>,
    ) -> Result<(), String> {
        let role_name = format!("tenant:{tenant_slug}");
        let pattern = format!("tenant__{tenant_slug}__*");
        self.try_add_role(medulla_identity_core_types::acl::Role::new(
            role_name.clone(),
        ))?;
        self.try_add_grant(medulla_identity_core_types::acl::Grant {
            role: role_name.clone(),
            resource: medulla_identity_core_types::acl::ResourceSelector::Pattern(pattern.clone()),
            action: medulla_identity_core_types::acl::RbacAction::Read,
            effect: medulla_identity_core_types::acl::GrantEffect::Allow,
        })?;
        self.try_add_grant(medulla_identity_core_types::acl::Grant {
            role: role_name.clone(),
            resource: medulla_identity_core_types::acl::ResourceSelector::Pattern(pattern),
            action: medulla_identity_core_types::acl::RbacAction::Write,
            effect: medulla_identity_core_types::acl::GrantEffect::Allow,
        })?;
        self.try_add_grant(medulla_identity_core_types::acl::Grant {
            role: role_name.clone(),
            resource: medulla_identity_core_types::acl::ResourceSelector::Graph(
                COMMONS_GRAPH.to_string(),
            ),
            action: medulla_identity_core_types::acl::RbacAction::Read,
            effect: medulla_identity_core_types::acl::GrantEffect::Allow,
        })?;
        if let Some(identity) = creator_agent_id.and_then(|id| self.agents.get(id)) {
            if !identity.roles.contains(&role_name) {
                let mut updated = identity.clone();
                updated.roles.push(role_name);
                self.try_register_agent(updated)?;
            }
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
