//! What the identity store holds under a graph's name ends with the graph
//! (MEDULLA-IDENTITY-R778).

use medulla_identity_core_types::acl::ResourceSelector;
use medulla_identity_core_types::identity::policy_bundle::PolicyBundleScope;

use super::IdentityStore;

/// The prefix of the role the engine issues for one exact graph.
pub(super) const EXACT_GRAPH_ROLE_PREFIX: &str = "graph-sha256:";

impl IdentityStore {
    /// Remove every stored right that names `graph`: role grants, the engine's exact-graph
    /// role with its bindings, policy rules and bundles, and ownership apply records.
    /// Returns how many records changed.
    pub fn end_graph_access(&mut self, graph: &str) -> usize {
        let names = |resource: &ResourceSelector| matches!(resource, ResourceSelector::Graph(g) if g == graph);
        let mut changed = 0;
        let mut ended_roles = Vec::new();
        for (role_id, role) in &mut self.roles {
            let before = role.graph_grants.len();
            role.graph_grants.retain(|grant| !names(&grant.resource));
            if role.graph_grants.len() != before {
                changed += 1;
                // The engine refuses to bind an exact-graph role whose grants differ.
                if role_id.starts_with(EXACT_GRAPH_ROLE_PREFIX) {
                    ended_roles.push(role_id.clone());
                }
            }
        }
        for role_id in ended_roles {
            self.roles.remove(&role_id);
            for user in self.users.values_mut() {
                user.roles.remove(&role_id);
            }
            for group in self.groups.values_mut() {
                group.roles.remove(&role_id);
            }
            for roles in self.link_roles.values_mut() {
                roles.remove(&role_id);
            }
        }
        let scope = PolicyBundleScope::Graph {
            graph: graph.to_string(),
        };
        changed += usize::from(self.policy_bundles.remove(&scope.key()).is_some());
        // Only a bundle this call empties goes: a bundle cannot be bound without rules, and
        // one left empty would keep its scope from another bundle. Others are not touched.
        let mut emptied = Vec::new();
        for (key, bundle) in &mut self.policy_bundles {
            let before = bundle.rules.len();
            bundle.rules.retain(|rule| !names(&rule.resource_scope));
            if bundle.rules.len() != before {
                changed += 1;
                if bundle.rules.is_empty() {
                    emptied.push(key.clone());
                }
            }
        }
        for key in emptied {
            self.policy_bundles.remove(&key);
        }
        let before = self.ownership_records.len();
        self.ownership_records
            .retain(|_, record| record.graph != graph);
        changed + before - self.ownership_records.len()
    }
}

#[cfg(test)]
mod tests {
    use medulla_identity_core_types::acl::ResourceSelector;

    use super::super::tenant::read_write_grants;
    use super::{IdentityStore, EXACT_GRAPH_ROLE_PREFIX};
    use medulla_identity_core_types::acl::{GrantEffect, RbacAction};
    use medulla_identity_core_types::identity::access::RoleRecord;
    use medulla_identity_core_types::identity::policy_bundle::{
        PolicyBundleScope, PolicyRule, PolicyRuleBundle, POLICY_BUNDLE_SCHEMA_VERSION,
    };

    fn bundle(scope: &str, graphs: &[&str]) -> PolicyRuleBundle {
        PolicyRuleBundle {
            schema_version: POLICY_BUNDLE_SCHEMA_VERSION,
            bundle_id: scope.to_string(),
            scope: PolicyBundleScope::Graph {
                graph: scope.to_string(),
            },
            rules: graphs
                .iter()
                .map(|graph| PolicyRule {
                    principal_group: "readers".to_string(),
                    action: RbacAction::Read,
                    resource_scope: ResourceSelector::Graph(graph.to_string()),
                    effect: GrantEffect::Allow,
                })
                .collect(),
        }
    }

    // spec: MEDULLA-IDENTITY-R778
    #[test]
    fn a_graphs_end_leaves_a_foreign_empty_bundle_bound() {
        let mut store = IdentityStore::default();
        for bound in [bundle("shared", &["gone"]), bundle("foreign", &[])] {
            store.policy_bundles.insert(bound.scope.key(), bound);
        }
        assert_eq!(store.end_graph_access("gone"), 1);
        assert_eq!(
            store.policy_bundles.keys().collect::<Vec<_>>(),
            ["graph:foreign"]
        );
    }

    fn role(id: &str, graph: &str) -> RoleRecord {
        RoleRecord {
            role_id: id.to_string(),
            name: id.to_string(),
            description: None,
            builtin: false,
            scopes: Default::default(),
            graph_grants: read_write_grants(ResourceSelector::Graph(graph.to_string())),
        }
    }

    // spec: MEDULLA-IDENTITY-R778
    #[test]
    fn a_graphs_end_removes_its_exact_role_and_the_grants_that_name_it() {
        let exact = format!("{EXACT_GRAPH_ROLE_PREFIX}ab");
        let mut store = IdentityStore::default();
        for record in [
            role(&exact, "gone"),
            role("readers", "gone"),
            role("kept", "other"),
        ] {
            store.roles.insert(record.role_id.clone(), record);
        }
        assert_eq!(store.end_graph_access("gone"), 2);
        assert!(!store.roles.contains_key(&exact));
        assert!(store.roles["readers"].graph_grants.is_empty());
        assert_eq!(store.roles["kept"].graph_grants.len(), 2);
        assert_eq!(store.end_graph_access("gone"), 0);
    }
}
