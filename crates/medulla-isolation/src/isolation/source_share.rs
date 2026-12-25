//! Who may use a foreign source its owner shares (MEDULLA-UNIFIED-DATA-PLANE-R765).
//!
//! The right is one role with one exact `Read` grant on the source's reserved resource name. A
//! principal the identity store owns holds it as a store role, because the store rebuilds that
//! principal's identity at each of its operations; any other principal holds the role of the
//! policy. Both are read the same way: through the grant, never through the name of the role.
//!
//! One change is one durable write: every named principal has the right afterwards, or none got it.

use medulla_identity_core_types::identity::{AuditRecord, IdentityEvent, IdentityRefusal};

use super::identity_store_admin::{AuditActor, PendingAuditAnnotate};
use super::IsolationLayer;

/// One shared source, as the policy names it.
#[derive(Debug, Clone, Copy)]
pub struct SharedSource<'a> {
    /// The name a grantee addresses the source by, for the audit entry.
    pub name: &'a str,
    /// The role of the policy that conveys the use.
    pub role: &'a str,
    /// The reserved resource the grant names.
    pub resource: &'a str,
}

/// What a change does for the principals it names.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Change {
    Share,
    Withdraw,
}

impl IsolationLayer {
    /// Let each of `grantees` use `source`. A grantee who is not registered, or whose account is
    /// not active, refuses the whole call and nobody gets the right.
    pub fn try_share_source(
        &mut self,
        source: SharedSource<'_>,
        grantees: &[String],
        actor: AuditActor<'_>,
    ) -> Result<(), String> {
        self.change_source_users(source, grantees, actor, Change::Share)
    }

    /// Take the use of `source` from each of `grantees`, also from one whose account is not
    /// active. One who does not hold it changes nothing.
    pub fn try_unshare_source(
        &mut self,
        source: SharedSource<'_>,
        grantees: &[String],
        actor: AuditActor<'_>,
    ) -> Result<(), String> {
        self.change_source_users(source, grantees, actor, Change::Withdraw)
    }

    /// End every share of a source that is removed, so that a later source of the same owner and
    /// name starts without grantees. Returns how many records changed.
    pub fn try_end_source_shares(
        &mut self,
        source: SharedSource<'_>,
        actor: AuditActor<'_>,
    ) -> Result<usize, String> {
        let target = format!("foreign source {}: every share ended", source.name);
        self.end_exact_access(source.resource, Some(source.role), &target, actor)
    }

    fn change_source_users(
        &mut self,
        source: SharedSource<'_>,
        grantees: &[String],
        actor: AuditActor<'_>,
        change: Change,
    ) -> Result<(), String> {
        let previous = (self.rbac.clone(), self.agents.clone());
        let written = self.write_source_users(source, grantees, actor, change);
        if written.is_err() {
            (self.rbac, self.agents) = previous;
        }
        written
    }

    fn write_source_users(
        &mut self,
        source: SharedSource<'_>,
        grantees: &[String],
        actor: AuditActor<'_>,
        change: Change,
    ) -> Result<(), String> {
        let before_seq = self.rbac.identity_store().audit_trail().last_seq();
        let before_digest = self.image_digest();
        let mut changed = false;
        for grantee in grantees {
            if !self.change_source_user(source, grantee, change)? {
                continue;
            }
            changed = true;
            let done = match change {
                Change::Share => "shared with",
                Change::Withdraw => "withdrawn from",
            };
            self.rbac.identity_store_mut().record(AuditRecord {
                at_ms: actor.now_ms,
                actor: actor.principal.to_string(),
                event: IdentityEvent::RbacPolicyChanged,
                target: Some(grantee.clone()),
                ip_prefix: None,
                detail: format!("foreign source {} {done} {grantee}", source.name),
                tenant: actor.tenant.clone(),
                authorization_digest: None,
            });
        }
        if !changed {
            return Ok(());
        }
        self.project_identity_store();
        self.pending_audit_annotate = Some(PendingAuditAnnotate {
            before_seq,
            expected_last_seq: self.rbac.identity_store().audit_trail().last_seq(),
            tenant: actor.tenant,
            before_digest,
        });
        self.persist_state()
    }

    /// Change the right of one principal in memory. Returns whether anything changed.
    fn change_source_user(
        &mut self,
        source: SharedSource<'_>,
        grantee: &str,
        change: Change,
    ) -> Result<bool, String> {
        let unknown =
            || format!("INVALID_ARGUMENT: grantee {grantee} is not a registered principal");
        if self.rbac.identity_store().manages(grantee) {
            let store = self.rbac.identity_store_mut();
            return match change {
                Change::Withdraw => Ok(store.unbind_exact_read(grantee, source.resource)),
                Change::Share => {
                    store
                        .bind_exact_read(grantee, source.resource)
                        .map_err(|refusal| match refusal {
                            IdentityRefusal::NotAuthorized => unknown(),
                            refusal => refusal.to_string(),
                        })
                }
            };
        }
        let Some(identity) = self.agents.get_mut(grantee) else {
            return match change {
                Change::Withdraw => Ok(false),
                Change::Share => Err(unknown()),
            };
        };
        let held = identity.roles.len();
        identity.roles.retain(|role| role != source.role);
        let had = identity.roles.len() != held;
        if change == Change::Share {
            identity.roles.push(source.role.to_string());
        }
        Ok(had != (change == Change::Share))
    }
}
