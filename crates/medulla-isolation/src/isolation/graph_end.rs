//! The rights that name a graph end with the graph (MEDULLA-IDENTITY-R778).

use medulla_identity_core_types::acl::ResourceSelector;
use medulla_identity_core_types::identity::IdentityEvent;

use super::identity_store_admin::AuditActor;
use super::IsolationLayer;

/// The graphs of the engine's own list whose provisioned access is never removed.
const ENGINE_GRAPHS: &[&str] = &["__commons__", "__control__"];

impl IsolationLayer {
    /// Remove every standing right that names `graph`, in one durable write with an audit
    /// entry: direct grants, what the identity store holds under the name, and elevations.
    /// Returns how many records changed; nothing is written when there is none.
    pub fn try_end_graph_access(
        &mut self,
        graph: &str,
        actor: AuditActor<'_>,
    ) -> Result<usize, String> {
        if ENGINE_GRAPHS.contains(&graph) {
            return Ok(0);
        }
        self.end_exact_access(graph, None, &format!("graph:{graph} access removed"), actor)
    }

    /// Remove every standing right that names exactly `resource`, and `role` with every binding
    /// of it, in one durable write whose audit entry names `target`.
    pub(super) fn end_exact_access(
        &mut self,
        resource: &str,
        role: Option<&str>,
        target: &str,
        actor: AuditActor<'_>,
    ) -> Result<usize, String> {
        let previous = self.rbac.clone();
        let previous_agents = self.agents.clone();
        let named: Vec<_> = self
            .rbac
            .grants()
            .iter()
            .filter(|grant| matches!(&grant.resource, ResourceSelector::Graph(g) if g == resource))
            .cloned()
            .collect();
        let mut changed = named.len();
        for grant in &named {
            self.rbac.remove_grant(grant);
        }
        if let Some(role) = role {
            self.rbac.remove_role(role);
            for identity in self.agents.values_mut() {
                let held = identity.roles.len();
                identity.roles.retain(|name| name != role);
                changed += held - identity.roles.len();
            }
        }
        changed += self.rbac.identity_store_mut().end_graph_access(resource);
        changed += self
            .rbac
            .elevations_mut()
            .revoke_graph(resource, actor.now_ms);
        if changed == 0 {
            return Ok(0);
        }
        self.project_identity_store();
        // The first-setup state stays as it is: a removal gives nobody anything, and deleting
        // a graph must not close the setup of an engine that has not had one.
        let written = self.audited(actor, IdentityEvent::RbacPolicyChanged, target, |layer| {
            layer.persist_state()
        });
        if let Err(error) = written {
            self.rbac = previous;
            self.agents = previous_agents;
            return Err(error);
        }
        Ok(changed)
    }

    /// Record in the audit trail that a delete failed after the rights of its graph were
    /// removed.
    pub fn try_audit_delete_failed_after_access_end(
        &mut self,
        graph: &str,
        actor: AuditActor<'_>,
    ) -> Result<(), String> {
        let target = format!("graph:{graph} delete failed, access already removed");
        self.audited(actor, IdentityEvent::RbacPolicyChanged, &target, |layer| {
            layer.persist_state()
        })
    }
}
