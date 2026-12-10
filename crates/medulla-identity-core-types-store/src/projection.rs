//! The identity store's effective-authority resolution and its RBAC projection.

use std::collections::BTreeSet;

use medulla_identity_core_types::acl::{AgentIdentity, AgentRole, Grant, Role};
use medulla_identity_core_types::identity::policy_bundle::lower;
use medulla_identity_core_types::identity::projection::{
    rbac_role_name, PrincipalResolution, RbacProjection,
};
use medulla_identity_core_types::identity::scope::ScopeClassifier;
use medulla_identity_core_types::identity::{IdentityRefusal, RBAC_ROLE_PREFIX};

use crate::store::IdentityStore;

impl IdentityStore {
    /// Roles and groups reaching `principal_id`, without scopes.
    pub(crate) fn effective_roles(
        &self,
        principal_id: &str,
    ) -> (BTreeSet<String>, BTreeSet<String>) {
        let mut roles: BTreeSet<String> = self
            .users
            .get(principal_id)
            .map(|user| user.roles.clone())
            .unwrap_or_default();
        let mut groups = BTreeSet::new();
        for group in self.groups.values() {
            if group.members.contains_key(principal_id) {
                groups.insert(group.group_id.clone());
                roles.extend(group.roles.iter().cloned());
            }
        }
        for (key, mapped) in &self.link_roles {
            let owned = self
                .links
                .get(key)
                .is_some_and(|link| link.principal_id == principal_id);
            if owned {
                roles.extend(mapped.iter().cloned());
            }
        }
        (roles, groups)
    }

    /// The registered scopes `roles` carry.
    pub(crate) fn scopes_of(
        &self,
        roles: &BTreeSet<String>,
        classifier: &dyn ScopeClassifier,
    ) -> BTreeSet<String> {
        roles
            .iter()
            .filter_map(|role| self.roles.get(role))
            .flat_map(|role| role.scopes.iter())
            .filter(|scope| classifier.class_of(scope).is_some())
            .cloned()
            .collect()
    }

    /// The registered scopes an engine agent's RBAC `role_names` confer now
    /// (MEDULLA-IDENTITY-R761.1.4): each name that is a store role's RBAC name
    /// (`RBAC_ROLE_PREFIX` + role id) contributes that role's scopes; any other name
    /// confers none.
    pub fn scopes_of_rbac_roles(
        &self,
        role_names: &[String],
        classifier: &dyn ScopeClassifier,
    ) -> BTreeSet<String> {
        let roles: BTreeSet<String> = role_names
            .iter()
            .filter_map(|name| name.strip_prefix(RBAC_ROLE_PREFIX))
            .map(str::to_string)
            .collect();
        self.scopes_of(&roles, classifier)
    }

    /// A principal's full resolution.
    pub fn resolve(
        &self,
        principal_id: &str,
        classifier: &dyn ScopeClassifier,
    ) -> Result<PrincipalResolution, IdentityRefusal> {
        let user = self
            .users
            .get(principal_id)
            .ok_or(IdentityRefusal::NotFound)?;
        let (roles, groups) = self.effective_roles(principal_id);
        let scopes = self.scopes_of(&roles, classifier);
        let mfa_required = groups
            .iter()
            .filter_map(|group| self.groups.get(group))
            .any(|group| group.mfa_required);
        Ok(PrincipalResolution {
            request_context: (),
            principal_id: principal_id.to_string(),
            username: user.username.clone(),
            kind: user.kind,
            status: user.status,
            is_bootstrap: user.is_bootstrap,
            roles,
            groups,
            scopes,
            mfa_required,
            mfa_enrolled: self.mfa_enrolled(principal_id),
            session_mfa_pending: false,
            session_record: None,
        })
    }

    /// Whether `principal_id` has a confirmed second factor (a confirmed
    /// TOTP factor or any WebAuthn credential).
    pub(crate) fn mfa_enrolled(&self, principal_id: &str) -> bool {
        self.totp_confirmed(principal_id) || self.has_webauthn(principal_id)
    }

    /// Whether `principal_id` has a confirmed TOTP factor.
    pub(crate) fn totp_confirmed(&self, principal_id: &str) -> bool {
        self.totp
            .get(principal_id)
            .is_some_and(|record| record.confirmed_at_ms.is_some())
    }

    /// The RBAC state this store owns, computed from scratch.
    pub fn rbac_projection(&self) -> RbacProjection {
        let mut projection = RbacProjection::default();
        for role in self.roles.values() {
            let name = rbac_role_name(&role.role_id);
            projection.roles.push(Role::new(name.clone()));
            projection
                .grants
                .extend(role.graph_grants.iter().map(|grant| Grant {
                    role: name.clone(),
                    resource: grant.resource.clone(),
                    action: grant.action,
                    effect: grant.effect,
                }));
        }
        // MEDULLA-IDENTITY-R702: every applied policy bundle lowers to `idm:policy:` roles
        // and grants, held by the active members of each rule's group.
        for bundle in self.policy_bundles.values() {
            let compiled = super::policy_bundle::lower(bundle);
            projection.roles.extend(compiled.roles);
            projection.grants.extend(compiled.grants);
        }
        for user in self.users.values() {
            projection.managed.insert(user.principal_id.clone());
            if !user.status.is_active() {
                continue;
            }
            let (roles, groups) = self.effective_roles(&user.principal_id);
            let mut role_names: BTreeSet<String> =
                roles.iter().map(|role| rbac_role_name(role)).collect();
            role_names.extend(self.policy_roles_for(&groups));
            projection.identities.insert(
                user.principal_id.clone(),
                AgentIdentity {
                    agent_id: user.principal_id.clone(),
                    role: AgentRole::Agent,
                    teams: Vec::new(),
                    roles: role_names.into_iter().collect(),
                },
            );
        }
        projection
    }
}
