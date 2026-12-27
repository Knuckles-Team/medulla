//! What an actor may do NOW: the one authority every identity path asks.
//!
//! A verified token says what its principal held when it was minted. For a
//! principal this store owns, the store says what it holds now, and both must
//! agree -- so disabling, deprovisioning or demoting a principal takes effect
//! on the tokens it already carries, not only on the ones it is issued next.

use super::IdentityStore;
use medulla_identity_core_types::identity::ops::{
    IdentityOp, OpAuthority, IDENTITY_ADMIN_SCOPE, IDENTITY_SELF_SCOPE,
};
use medulla_identity_core_types::identity::scope::ScopeClassifier;
use medulla_identity_core_types::identity::stamp::{IdentityActor, IdentityStamp};
use medulla_identity_core_types::identity::IdentityRefusal;

/// By what a caller may administer, broker, provision or set up the identity store
/// (MEDULLA-IDENTITY-R765.12). The scope in the verified token is needed with each of them and
/// is never enough alone.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AdmittedBy {
    /// The store manages the caller, and its present roles give the scope.
    StoreRole,
    /// The caller is the System identity of the engine.
    System,
    /// The caller holds Admin on the engine by a role of its own.
    EngineAdmin,
    /// The one-time System bootstrap has not run yet: this is the first setup.
    FirstSetup,
    /// The operator's command on the files of a stopped store, acting as an identity of it.
    OfflineCommand,
    /// The setting of the one provider the operation names, names the caller.
    ProviderSetting,
}

impl AdmittedBy {
    /// What the audit entry of the operation says.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::StoreRole => "admitted_by=store_role",
            Self::System => "admitted_by=system_identity",
            Self::EngineAdmin => "admitted_by=engine_admin",
            Self::FirstSetup => "admitted_by=first_setup",
            Self::OfflineCommand => "admitted_by=offline_command",
            Self::ProviderSetting => "admitted_by=provider_setting",
        }
    }
}

impl IdentityStore {
    /// Whether `actor` holds `scope` NOW -- the one authority every identity
    /// path asks (the op families, the administrator override on a single
    /// credential, the SQL relations).
    ///
    /// The verified token must carry the exact scope. For a principal this
    /// store owns that is necessary and NOT sufficient: the store must still
    /// back it -- the principal is active and its current roles still resolve
    /// to the scope. A token minted before the principal was disabled,
    /// deprovisioned or taken out of the role therefore holds nothing, however
    /// long it has left to live. A principal the store does not own (the
    /// identity of a service, for one) has no record here, so for it this answers what its
    /// verified token says. That is enough to read the redacted directory. To administer,
    /// broker, provision or set up asks [`Self::admitted_by`].
    pub fn holds_now(
        &self,
        actor: &IdentityActor,
        scope: &str,
        classifier: &dyn ScopeClassifier,
    ) -> bool {
        if !actor.holds(scope) {
            return false;
        }
        let Some(user) = self.users.get(&actor.principal_id) else {
            return true;
        };
        let (roles, _) = self.effective_roles(&actor.principal_id);
        user.status.is_active() && self.scopes_of(&roles, classifier).contains(scope)
    }

    /// Whether `actor` may read the redacted identity directory now.
    pub fn reads_directory(&self, actor: &IdentityActor, classifier: &dyn ScopeClassifier) -> bool {
        OpAuthority::Read
            .scopes()
            .iter()
            .any(|scope| self.holds_now(actor, scope, classifier))
    }

    /// By what `actor` may use one of `scopes` now, or `None` when it may not: the store backs
    /// the scope of a caller it manages; for any other caller the token carries the scope and
    /// `engine` is the standing the caller has in the engine itself.
    pub fn admitted_by(
        &self,
        actor: &IdentityActor,
        scopes: &[&str],
        classifier: &dyn ScopeClassifier,
        engine: Option<AdmittedBy>,
    ) -> Option<AdmittedBy> {
        if !scopes
            .iter()
            .any(|scope| self.holds_now(actor, scope, classifier))
        {
            return None;
        }
        if self.manages(&actor.principal_id) {
            return Some(AdmittedBy::StoreRole);
        }
        engine
    }

    /// By what the stamped actor is admitted to `op`, for the operations that need more than the
    /// scope; `None` for the others and for a caller that is not admitted.
    pub(super) fn admission(
        &self,
        op: &IdentityOp,
        actor: &IdentityActor,
        classifier: &dyn ScopeClassifier,
        engine: Option<AdmittedBy>,
    ) -> Option<AdmittedBy> {
        let authority = op.meta().authority;
        if authority.direct_only() && actor.delegated {
            return None;
        }
        match authority {
            OpAuthority::Admin | OpAuthority::Broker | OpAuthority::FirstRun => {
                self.admitted_by(actor, authority.scopes(), classifier, engine)
            }
            OpAuthority::Provision => match op {
                IdentityOp::Idp(op) => self.provisions(op, actor, classifier, engine),
                _ => None,
            },
            OpAuthority::Read
            | OpAuthority::SelfService
            | OpAuthority::Directory
            | OpAuthority::SelfOrAdmin
            | OpAuthority::OwnRun => None,
        }
    }

    /// Whether the stamped actor holds the exact authority `op` needs; `engine` is its standing
    /// in the engine itself. The
    /// boundary calls this BEFORE deriving (argon2id, unsealing), so an
    /// unauthorized caller never makes the engine do that work; `apply` asks
    /// again against the store the op is applied to, so authority revoked
    /// while the derivation ran is not honored.
    pub fn authorize(
        &self,
        op: &IdentityOp,
        stamp: &IdentityStamp,
        classifier: &dyn ScopeClassifier,
        engine: Option<AdmittedBy>,
    ) -> Result<(), IdentityRefusal> {
        let actor = &stamp.actor;
        let authority = op.meta().authority;
        // The ledger asked for the scope of a run; whose delegation it is, the op compares.
        let holds_one = authority == OpAuthority::OwnRun
            || authority
                .scopes()
                .iter()
                .any(|scope| self.holds_now(actor, scope, classifier));
        let standing = match authority {
            OpAuthority::SelfService => self.is_active(&actor.principal_id),
            OpAuthority::SelfOrAdmin => self.self_or_admin(actor, classifier, engine),
            OpAuthority::Admin
            | OpAuthority::Broker
            | OpAuthority::FirstRun
            | OpAuthority::Provision => self.admission(op, actor, classifier, engine).is_some(),
            OpAuthority::Read | OpAuthority::Directory | OpAuthority::OwnRun => true,
        };
        let allowed = holds_one && standing;
        if allowed {
            Ok(())
        } else {
            Err(IdentityRefusal::NotAuthorized)
        }
    }

    /// Direct `identity:admin` held now: the administrator override.
    pub(crate) fn administers(
        &self,
        actor: &IdentityActor,
        classifier: &dyn ScopeClassifier,
        engine: Option<AdmittedBy>,
    ) -> bool {
        !actor.delegated
            && self
                .admitted_by(actor, &[IDENTITY_ADMIN_SCOPE], classifier, engine)
                .is_some()
    }

    /// `identity:admin` from a direct actor, or `identity:self` from an
    /// active principal (the op then acts only on the actor's own records).
    fn self_or_admin(
        &self,
        actor: &IdentityActor,
        classifier: &dyn ScopeClassifier,
        engine: Option<AdmittedBy>,
    ) -> bool {
        self.administers(actor, classifier, engine)
            || (self.holds_now(actor, IDENTITY_SELF_SCOPE, classifier)
                && self.is_active(&actor.principal_id))
    }
}
