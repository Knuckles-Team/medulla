//! Binding policy rule bundles into the identity store: compile against the
//! store's groups, apply, bind, unbind, and the roles a bundle gives a member.

use std::collections::BTreeSet;

use medulla_identity_core_types::acl::{GrantEffect, RbacAction, ResourceSelector};
use medulla_identity_core_types::identity::policy_bundle::{
    lower, rule_role_name, CompiledPolicy, PolicyBundleOp, PolicyBundleScope, PolicyRuleBundle,
    MAX_POLICY_BUNDLES,
};
use medulla_identity_core_types::identity::stamp::IdentityStamp;
use medulla_identity_core_types::identity::views::IdentityReply;
use medulla_identity_core_types::identity::{IdentityEvent, IdentityRefusal};

use crate::store::IdentityStore;

/// Compile a bundle against the store: every rule's group must exist, and under a graph scope
/// every rule's resource must be that graph or a label. A failure is
/// [`IdentityRefusal::InvalidRequest`].
pub fn compile(
    bundle: &PolicyRuleBundle,
    store: &IdentityStore,
) -> Result<CompiledPolicy, IdentityRefusal> {
    bundle.check_shape()?;
    for rule in &bundle.rules {
        if !store.groups.contains_key(&rule.principal_group) {
            return Err(IdentityRefusal::InvalidRequest);
        }
        if let PolicyBundleScope::Graph { graph } = &bundle.scope {
            match &rule.resource_scope {
                ResourceSelector::Graph(named) if named == graph => {}
                ResourceSelector::Label(_) => {}
                _ => return Err(IdentityRefusal::InvalidRequest),
            }
        }
    }
    Ok(lower(bundle))
}

impl IdentityStore {
    /// The applied bundles, by scope key.
    pub fn policy_bundles(&self) -> &std::collections::BTreeMap<String, PolicyRuleBundle> {
        &self.policy_bundles
    }

    /// Apply one policy op. The store has already authorized the op as `identity:admin`.
    pub(super) fn apply_policy(
        &mut self,
        op: &PolicyBundleOp,
        stamp: &IdentityStamp,
        now_ms: u64,
    ) -> Result<IdentityReply, IdentityRefusal> {
        match op {
            // Answered by `reads`.
            PolicyBundleOp::Validate { .. } => Err(IdentityRefusal::InvalidRequest),
            PolicyBundleOp::Bind { bundle } => self.bind_policy(bundle, stamp, now_ms),
            PolicyBundleOp::Unbind { scope } => self.unbind_policy(scope, stamp, now_ms),
        }
    }

    /// What `bundle` compiles to, without binding it.
    pub(crate) fn validated_policy(
        &self,
        bundle: &PolicyRuleBundle,
    ) -> Result<IdentityReply, IdentityRefusal> {
        let compiled = compile(bundle, self)?;
        Ok(IdentityReply::PolicyCompiled {
            roles: compiled.roles,
            grants: compiled.grants,
        })
    }

    fn bind_policy(
        &mut self,
        bundle: &PolicyRuleBundle,
        stamp: &IdentityStamp,
        now_ms: u64,
    ) -> Result<IdentityReply, IdentityRefusal> {
        compile(bundle, self)?;
        self.refuse_self_authorization(bundle, &stamp.actor.principal_id)?;
        let key = bundle.scope.key();
        if let Some(bound) = self.policy_bundles.get(&key) {
            if bound.bundle_id != bundle.bundle_id {
                return Err(IdentityRefusal::PolicyScopeBound);
            }
            if bound == bundle {
                return Ok(IdentityReply::Done { changed: false });
            }
        }
        // Two scopes sharing a bundle id would share role names, and so merge their grants.
        if self
            .policy_bundles
            .iter()
            .any(|(other, bound)| *other != key && bound.bundle_id == bundle.bundle_id)
        {
            return Err(IdentityRefusal::Collision);
        }
        if !self.policy_bundles.contains_key(&key)
            && self.policy_bundles.len() >= MAX_POLICY_BUNDLES
        {
            return Err(IdentityRefusal::Full);
        }
        self.policy_bundles.insert(key.clone(), bundle.clone());
        self.audit_event(stamp, now_ms, IdentityEvent::PolicyBound, Some(&key));
        Ok(IdentityReply::Done { changed: true })
    }

    fn unbind_policy(
        &mut self,
        scope: &PolicyBundleScope,
        stamp: &IdentityStamp,
        now_ms: u64,
    ) -> Result<IdentityReply, IdentityRefusal> {
        let key = scope.key();
        if self.policy_bundles.remove(&key).is_none() {
            return Err(IdentityRefusal::NotFound);
        }
        self.audit_event(stamp, now_ms, IdentityEvent::PolicyUnbound, Some(&key));
        Ok(IdentityReply::Done { changed: true })
    }

    /// No caller raises its own authority by the bundle it binds: a rule that allows `Admin`
    /// to a group containing the binding actor is refused.
    fn refuse_self_authorization(
        &self,
        bundle: &PolicyRuleBundle,
        actor: &str,
    ) -> Result<(), IdentityRefusal> {
        let raises = bundle.rules.iter().any(|rule| {
            rule.action == RbacAction::Admin
                && rule.effect == GrantEffect::Allow
                && self
                    .groups
                    .get(&rule.principal_group)
                    .is_some_and(|group| group.members.contains_key(actor))
        });
        if raises {
            Err(IdentityRefusal::PolicySelfAuthorization)
        } else {
            Ok(())
        }
    }

    /// The `idm:policy:` role names the applied bundles give a principal who belongs to
    /// `groups`.
    pub(super) fn policy_roles_for(&self, groups: &BTreeSet<String>) -> BTreeSet<String> {
        self.policy_bundles
            .values()
            .flat_map(|bundle| {
                bundle
                    .rules
                    .iter()
                    .filter(|rule| groups.contains(&rule.principal_group))
                    .map(|rule| rule_role_name(&bundle.bundle_id, &rule.principal_group))
            })
            .collect()
    }
}
