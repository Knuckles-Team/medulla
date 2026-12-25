//! Engine-created tenant grants for principals owned by the identity store.
//! These use ordinary store roles, so identity role/binding revocation remains
//! authoritative. No roles are imported from the projected RBAC identity.

use sha2::{Digest, Sha256};

use super::IdentityStore;
use medulla_identity_core_types::identity::access::RoleRecord;
use medulla_identity_core_types::identity::requests_admin::RoleGraphGrant;
use medulla_identity_core_types::identity::{IdentityRefusal, MAX_ROLES};
use medulla_identity_core_types::{acl::GrantEffect, acl::RbacAction, acl::ResourceSelector};

/// MEDULLA-IDENTITY-R765.4 / MEDULLA-IDENTITY-R006: the engine-issued
/// authority of the one tenant role — the commons Read exception grant
/// issued with the tenant membership role, and nothing else. A tenant graph
/// is read and written through the chokepoint's tenant-role leg
/// (MEDULLA-IDENTITY-R765.3); per-graph grants exist only for the
/// tenant-tree shared links ([`IdentityStore::provision_exact_graph_access`])
/// and the explicit elevations.
pub(super) fn engine_tenant_grants() -> Vec<RoleGraphGrant> {
    vec![RoleGraphGrant {
        resource: ResourceSelector::Graph(
            medulla_identity_core_types_relations::tenancy::COMMONS_GRAPH.to_string(),
        ),
        action: RbacAction::Read,
        effect: GrantEffect::Allow,
    }]
}

impl IdentityStore {
    /// Bind an active managed principal to a role that reads and writes exactly `graph`, never a
    /// pattern. The engine uses it for an internal graph it creates on the principal's behalf
    /// whose name carries no tenant (the staging graph of a sample extraction,
    /// MEDULLA-INGEST-WORKER-R002.14). The role is an ordinary store role named from the graph
    /// digest, so a revocation through the identity surface stays authoritative.
    pub fn provision_exact_graph_access(
        &mut self,
        principal: &str,
        graph: &str,
    ) -> Result<(), IdentityRefusal> {
        let grants = read_write_grants(ResourceSelector::Graph(graph.to_string()));
        self.bind_graph_role(principal, exact_role_id(graph), grants)
    }

    /// Bind an active managed principal to the role that reads exactly `resource`, the reserved
    /// name of one foreign source (MEDULLA-UNIFIED-DATA-PLANE-R765). Returns whether the
    /// principal did not hold it before.
    pub fn bind_exact_read(
        &mut self,
        principal: &str,
        resource: &str,
    ) -> Result<bool, IdentityRefusal> {
        let role_id = exact_role_id(resource);
        let held = self
            .users
            .get(principal)
            .is_some_and(|user| user.roles.contains(&role_id));
        let grant = RoleGraphGrant {
            resource: ResourceSelector::Graph(resource.to_string()),
            action: RbacAction::Read,
            effect: GrantEffect::Allow,
        };
        self.bind_graph_role(principal, role_id, vec![grant])?;
        Ok(!held)
    }

    /// Take the role of [`Self::bind_exact_read`] from `principal`, active or not. Returns
    /// whether the principal held it.
    pub fn unbind_exact_read(&mut self, principal: &str, resource: &str) -> bool {
        let role_id = exact_role_id(resource);
        self.users
            .get_mut(principal)
            .is_some_and(|user| user.roles.remove(&role_id))
    }

    /// Bind `principal` to `role_id` holding exactly `grants`. An existing
    /// role must hold exactly the engine-issued authority: a builtin role, a
    /// role with scopes, or a role whose grants differ refuses with
    /// [`IdentityRefusal::Collision`] and imports nothing — a name collision
    /// never smuggles authority into a binding. A repeated bind of the exact
    /// authority is a no-op on the grant set.
    pub(super) fn bind_graph_role(
        &mut self,
        principal: &str,
        role_id: String,
        grants: Vec<RoleGraphGrant>,
    ) -> Result<(), IdentityRefusal> {
        if !self.is_active(principal) {
            return Err(IdentityRefusal::NotAuthorized);
        }
        if let Some(role) = self.roles.get(&role_id) {
            if role.builtin || !role.scopes.is_empty() || role.graph_grants != grants {
                return Err(IdentityRefusal::Collision);
            }
        } else {
            if self.roles.len() >= MAX_ROLES {
                return Err(IdentityRefusal::Full);
            }
            self.roles.insert(
                role_id.clone(),
                RoleRecord {
                    role_id: role_id.clone(),
                    name: role_id.clone(),
                    description: None,
                    builtin: false,
                    scopes: Default::default(),
                    graph_grants: grants,
                },
            );
        }
        self.users
            .get_mut(principal)
            .ok_or(IdentityRefusal::NotFound)?
            .roles
            .insert(role_id);
        Ok(())
    }
}

/// The id of the engine's role for exactly one resource; `end_graph_access` removes it by its
/// prefix.
fn exact_role_id(resource: &str) -> String {
    format!(
        "{}{:x}",
        super::graph_end::EXACT_GRAPH_ROLE_PREFIX,
        Sha256::digest(resource.as_bytes())
    )
}

pub(super) fn read_write_grants(resource: ResourceSelector) -> Vec<RoleGraphGrant> {
    [RbacAction::Read, RbacAction::Write]
        .into_iter()
        .map(|action| RoleGraphGrant {
            resource: resource.clone(),
            action,
            effect: GrantEffect::Allow,
        })
        .collect()
}

/// The prefix of the one role a tenant's principals hold.
const TENANT_ROLE_PREFIX: &str = "tenant:";
/// The prefix of a tenant role whose tenant bytes are not an identifier.
const TENANT_DIGEST_ROLE_PREFIX: &str = "tenant-sha256:";

/// Whether `role` is a tenant role: the role the engine binds to every principal of one tenant,
/// in either of its two namings (MEDULLA-IDENTITY-R763).
pub fn is_tenant_role(role: &str) -> bool {
    [TENANT_ROLE_PREFIX, TENANT_DIGEST_ROLE_PREFIX]
        .into_iter()
        .any(|prefix| {
            role.strip_prefix(prefix)
                .is_some_and(|rest| !rest.is_empty())
        })
}

/// The tenant a tenant role names in clear, `None` for any other role and for the digest naming.
pub fn tenant_of_role(role: &str) -> Option<&str> {
    role.strip_prefix(TENANT_ROLE_PREFIX)
        .filter(|tenant| !tenant.trim().is_empty())
}

// Keep ordinary role IDs stable. The disjoint fallback namespace preserves exact
// tenant bytes without imposing identity identifier limits on graph names.
//
/// The one role the engine issues for a tenant: the deterministic id of the
/// (kind, id) owner record's tenant. Public for MEDULLA-IDENTITY-R765.3: the
/// access chokepoint decides a tenant graph by the caller's role in the
/// graph's recorded owning tenant.
pub fn tenant_role_id(tenant: &str) -> String {
    let role_id = format!("{TENANT_ROLE_PREFIX}{tenant}");
    if medulla_identity_core_types::identity::text::identifier(&role_id).is_ok() {
        role_id
    } else {
        format!(
            "{TENANT_DIGEST_ROLE_PREFIX}{:x}",
            Sha256::digest(tenant.as_bytes())
        )
    }
}

#[cfg(test)]
mod tests {
    use super::{is_tenant_role, tenant_role_id};

    // spec: MEDULLA-IDENTITY-R763
    #[test]
    fn both_tenant_role_namings_are_tenant_roles_and_nothing_else_is() {
        assert!(is_tenant_role(&tenant_role_id("acme")));
        assert!(is_tenant_role(&tenant_role_id("not an identifier!")));
        for role in [
            "tenant:",
            "tenant-sha256:",
            "graph-reader-acme",
            "admin",
            "tenants:acme",
        ] {
            assert!(!is_tenant_role(role), "{role}");
        }
    }
}
