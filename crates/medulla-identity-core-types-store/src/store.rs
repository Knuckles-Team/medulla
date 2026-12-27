//! The identity store: every record, and the one `apply` entry point that
//! authorizes an op against its stamped actor and runs its transition.
//!
//! `apply` mutates in place and may leave a partial change behind when it
//! refuses; the engine applies it to a CLONE and keeps the clone only on
//! success, so a refusal changes nothing (the same discipline as every RBAC
//! write). The store is serialized as part of the RBAC policy image, so an
//! identity change and its RBAC projection are one durable write.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use medulla_identity_core_types::identity::access::{GroupRecord, IdpConfig, RoleRecord};
use medulla_identity_core_types::identity::audit::{AuditRecord, AuditTrail, IdentityEvent};
use medulla_identity_core_types::identity::config::IdentityConfig;
use medulla_identity_core_types::identity::model::{
    ApiKeyRecord, ExternalIdentity, OneTimeToken, PasswordCredential, SessionRecord, TotpRecord,
    WebauthnRecord,
};
use medulla_identity_core_types::identity::ops::IdentityOp;
use medulla_identity_core_types::identity::requests_provision::DirectoryGroup;
use medulla_identity_core_types::identity::scope::ScopeClassifier;
use medulla_identity_core_types::identity::stamp::IdentityStamp;
use medulla_identity_core_types::identity::text::digest_hex;
use medulla_identity_core_types::identity::views::IdentityReply;
use medulla_identity_core_types::identity::IdentityRefusal;

mod access_ops;
mod approval_keys;
mod auth;
pub mod authority;
mod credentials;
pub mod delegation;
mod external;
mod graph_end;
mod import;
mod invariants;
mod mfa;
mod modes;
mod ownership;
mod provision;
mod recovery;
mod session_reference;
mod sessions;
mod tenant;
mod throttle;
mod tokens;
mod users;
mod verdict;
mod webauthn;
mod wire_logins;

pub use authority::AdmittedBy;
pub use tenant::{is_tenant_role, tenant_of_role, tenant_role_id};
pub use throttle::ThrottleEntry;

/// Session and API-key "last used" stamps move at most once per minute, so a
/// hot read path does not rewrite the durable image on every call.
pub const TOUCH_GRANULARITY_MS: u64 = 60_000;

/// One stored recovery code: only its hash, and when it was spent.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RecoveryCode {
    /// Hash of the recovery code; the code itself is never stored.
    pub code_hash: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    /// When the code was spent, if it has been.
    pub used_at_ms: Option<u64>,
}

/// Everything an apply needs besides the op and its stamp.
pub struct ApplyContext<'a> {
    /// The apply clock, in epoch milliseconds.
    pub now_ms: u64,
    /// Classifies each scope by who may hold it.
    pub classifier: &'a dyn ScopeClassifier,
    /// The standing the caller has in the engine itself, whoever manages it.
    pub engine: Option<AdmittedBy>,
}

/// The whole store. Every map is ordered, so the serialized image is
/// deterministic and a replica reaches byte-identical state.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct IdentityStore {
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub(super) approval_keys:
        BTreeMap<String, medulla_identity_core_types::identity::approval_key::ApprovalKeyRecord>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) config: Option<IdentityConfig>,
    /// The delegations the applied op concerns, lent by the store that keeps them one row each
    /// (MEDULLA-IDENTITY-R742.4). They are no part of the image.
    #[serde(skip)]
    pub(super) delegations:
        BTreeMap<String, medulla_identity_core_types::identity::delegation::DelegationRecord>,
    /// How many delegations are kept that did not end, as lent with the row.
    #[serde(skip)]
    pub(super) live_delegations: usize,
    /// Scope key (`tenant` or `graph:<graph>`) → the applied policy rule bundle
    /// (MEDULLA-IDENTITY-R702).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub(super) policy_bundles:
        BTreeMap<String, medulla_identity_core_types::identity::policy_bundle::PolicyRuleBundle>,
    /// `<graph>\0<plan_digest>` → the stored ownership apply (MEDULLA-IDENTITY-R700.5).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub(super) ownership_records:
        BTreeMap<String, medulla_identity_core_types::identity::OwnershipRecord>,
    /// Login → wire login record (MEDULLA-ENGINE-PARITY-R007.4). A record is never deleted.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub(super) wire_logins:
        BTreeMap<String, medulla_identity_core_types::identity::wire_login::WireLoginRecord>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub(super) users: BTreeMap<String, medulla_identity_core_types::identity::model::UserRecord>,
    /// Normalized username → principal id.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub(super) usernames: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub(super) passwords: BTreeMap<String, PasswordCredential>,
    /// Session-id hash → session.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub(super) sessions: BTreeMap<String, SessionRecord>,
    /// Token hash → one-time token.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub(super) one_time: BTreeMap<String, OneTimeToken>,
    /// Digest of `<idp_id>\0<assertion_id>` → the moment the id stops being remembered
    /// (MEDULLA-IDENTITY-R751).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub(super) assertions: BTreeMap<String, u64>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub(super) api_keys: BTreeMap<String, ApiKeyRecord>,
    /// Key id → public issuer key (MEDULLA-IDENTITY-R732).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub(super) issuer_keys:
        BTreeMap<String, medulla_identity_core_types::identity::credentials::IssuerKeyRecord>,
    /// Client id → SCIM client credential (MEDULLA-IDENTITY-R733).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub(super) scim_clients:
        BTreeMap<String, medulla_identity_core_types::identity::credentials::ScimClientRecord>,
    /// `<principal>\0<kind>` → the outstanding MFA challenge (MEDULLA-IDENTITY-R735).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub(super) mfa_challenges:
        BTreeMap<String, medulla_identity_core_types::identity::credentials::MfaChallengeRecord>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub(super) totp: BTreeMap<String, TotpRecord>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub(super) recovery: BTreeMap<String, Vec<RecoveryCode>>,
    /// Credential id → WebAuthn credential.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub(super) webauthn: BTreeMap<String, WebauthnRecord>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub(super) roles: BTreeMap<String, RoleRecord>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub(super) groups: BTreeMap<String, GroupRecord>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub(super) idps: BTreeMap<String, IdpConfig>,
    /// `<idp_id>\0<subject>` → link.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub(super) links: BTreeMap<String, ExternalIdentity>,
    /// IdP-mapped roles per link key, recomputed at every external login.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub(super) link_roles: BTreeMap<String, std::collections::BTreeSet<String>>,
    /// The claims a directory last provisioned per link key, so a directory
    /// group change can recompute the member's IdP bindings.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub(super) link_claims: BTreeMap<String, BTreeMap<String, Vec<String>>>,
    /// `<idp_id>\0<group_id>` → directory group (grants nothing by itself).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub(super) directory_groups: BTreeMap<String, DirectoryGroup>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub(super) throttle: BTreeMap<String, ThrottleEntry>,
    #[serde(default, skip_serializing_if = "AuditTrail::is_empty")]
    pub(super) audit: AuditTrail,
}

/// Whether an op can change who holds which scope, so the class invariants
/// must be re-checked over the whole store before it is kept.
fn reshapes_authority(op: &IdentityOp) -> bool {
    match op {
        IdentityOp::Config(_)
        | IdentityOp::User(_)
        | IdentityOp::Access(_)
        | IdentityOp::Idp(_) => op.is_mutation(),
        IdentityOp::Delegation(_) | IdentityOp::Policy(_) | IdentityOp::WireLogin(_) => false,
        IdentityOp::Credential(op) => {
            matches!(
                op,
                medulla_identity_core_types::identity::ops::CredentialOp::ExternalLogin { .. }
            )
        }
        IdentityOp::Token(op) => matches!(
            op,
            medulla_identity_core_types::identity::ops::TokenOp::IssueApiKey { .. }
                | medulla_identity_core_types::identity::ops::TokenOp::RedeemOneTime { .. }
        ),
        IdentityOp::Session(_) | IdentityOp::Mfa(_) => false,
    }
}

/// The key of one IdP link.
pub(crate) fn link_key(idp_id: &str, subject: &str) -> String {
    format!("{idp_id}\0{subject}")
}

impl IdentityStore {
    /// Whether nothing was ever written (the store is then omitted from the
    /// RBAC image, so an engine that never uses it keeps its bytes).
    pub fn is_empty(&self) -> bool {
        self == &Self::default()
    }

    /// The identity configuration, once the store is initialized.
    pub fn config(&self) -> Option<&IdentityConfig> {
        self.config.as_ref()
    }

    /// Whether `principal_id` is a principal this store owns. The RBAC
    /// projection owns exactly these identities; `RegisterIdentity` for one
    /// of them is refused so the two paths never race.
    pub fn manages(&self, principal_id: &str) -> bool {
        self.users.contains_key(principal_id)
    }

    /// The principal a normalized username names and its stored password
    /// hash, for the boundary's verify. A known principal with no password
    /// still answers its id, so the verdict names it (and is `bad`).
    pub fn sign_in_target(&self, username: &str) -> (Option<&str>, Option<&str>) {
        let principal = self.usernames.get(username).map(String::as_str);
        let hash = principal
            .and_then(|principal| self.passwords.get(principal))
            .map(|credential| credential.hash.as_str());
        (principal, hash)
    }

    /// One principal's record.
    pub fn user(
        &self,
        principal_id: &str,
    ) -> Option<&medulla_identity_core_types::identity::model::UserRecord> {
        self.users.get(principal_id)
    }

    /// The principal an outstanding one-time token names.
    pub fn one_time_principal(&self, token_hash: &str) -> Option<&str> {
        self.one_time
            .get(token_hash)
            .and_then(|token| token.principal_id.as_deref())
    }

    /// The stored password hash and history of one principal.
    pub fn credential_of(&self, principal_id: &str) -> Option<&PasswordCredential> {
        self.passwords.get(principal_id)
    }

    /// The sealed TOTP secret of the principal behind a session hash, or of
    /// one principal directly.
    pub fn sealed_totp_of(&self, principal_id: &str) -> Option<&str> {
        self.totp
            .get(principal_id)
            .map(|record| record.sealed_secret.as_str())
    }

    /// The RFC 6238 hash variant the principal's TOTP record names, or
    /// `None` when the record names none and the SHA-1 default applies
    /// (MEDULLA-IDENTITY-R707.1).
    pub fn totp_hash_variant_of(&self, principal_id: &str) -> Option<&str> {
        self.totp
            .get(principal_id)
            .and_then(|record| record.hash_variant.as_deref())
    }

    /// The principal a live session hash belongs to. A session minted under
    /// an older mode epoch is not live for admission purposes either
    /// (MEDULLA-IDENTITY-R003.6).
    pub fn session_principal(&self, session_hash: &str, now_ms: u64) -> Option<&str> {
        self.sessions
            .get(session_hash)
            .filter(|session| self.session_admissible(session, now_ms))
            .map(|session| session.principal_id.as_str())
    }

    /// The kind of a principal this store owns.
    pub fn kind_of(
        &self,
        principal_id: &str,
    ) -> Option<medulla_identity_core_types::identity::model::UserKind> {
        self.users.get(principal_id).map(|user| user.kind)
    }

    /// The identity audit trail (read-only).
    pub fn audit_trail(&self) -> &AuditTrail {
        &self.audit
    }

    /// The identity audit trail (mutable; the write path annotates the
    /// entries it just recorded before the one durable save).
    pub fn audit_trail_mut(&mut self) -> &mut AuditTrail {
        &mut self.audit
    }

    /// Record an event that happened outside an identity op (RBAC writes,
    /// sampled denials) in the same trail.
    pub fn record(&mut self, record: AuditRecord) {
        self.audit.append(record);
    }

    /// Authorize `op` against its stamped actor and apply it.
    pub fn apply(
        &mut self,
        op: &IdentityOp,
        stamp: &IdentityStamp,
        ctx: &ApplyContext<'_>,
    ) -> Result<IdentityReply, IdentityRefusal> {
        self.authorize(op, stamp, ctx.classifier, ctx.engine)?;
        let admitted_by = self.admission(op, &stamp.actor, ctx.classifier, ctx.engine);
        self.audit
            .set_admitted_by(admitted_by.map(AdmittedBy::as_str));
        let reshapes = reshapes_authority(op);
        let administered = reshapes && self.has_active_administrator(ctx.classifier);
        let reply = self.dispatch(op, stamp, ctx);
        self.audit.set_admitted_by(None);
        let reply = reply?;
        if reshapes {
            self.validate(ctx.classifier)?;
        }
        if administered && !self.has_active_administrator(ctx.classifier) {
            return Err(IdentityRefusal::PreconditionFailed);
        }
        Ok(reply)
    }

    fn dispatch(
        &mut self,
        op: &IdentityOp,
        stamp: &IdentityStamp,
        ctx: &ApplyContext<'_>,
    ) -> Result<IdentityReply, IdentityRefusal> {
        if !matches!(
            op,
            IdentityOp::Config(
                medulla_identity_core_types::identity::ops::ConfigOp::Initialize { .. }
            )
        ) {
            self.require_initialized()?;
        }
        match op {
            IdentityOp::Config(op) => self.apply_config(op, stamp, ctx),
            IdentityOp::User(op) => self.apply_user(op, stamp, ctx),
            IdentityOp::Credential(op) => self.apply_credential(op, stamp, ctx),
            IdentityOp::Session(op) => self.apply_session(op, stamp, ctx),
            IdentityOp::Token(op) => self.apply_token(op, stamp, ctx),
            IdentityOp::Mfa(op) => self.apply_mfa(op, stamp, ctx),
            IdentityOp::Access(op) => self.apply_access(op, stamp, ctx),
            IdentityOp::Idp(op) => self.apply_idp(op, stamp, ctx),
            IdentityOp::Delegation(op) => self.apply_delegation(op, stamp, ctx),
            IdentityOp::Policy(op) => self.apply_policy(op, stamp, ctx.now_ms),
            IdentityOp::WireLogin(op) => self.apply_wire_login(op, stamp, ctx),
        }
    }

    fn require_initialized(&self) -> Result<&IdentityConfig, IdentityRefusal> {
        self.config.as_ref().ok_or(IdentityRefusal::NotInitialized)
    }

    pub(crate) fn is_active(&self, principal_id: &str) -> bool {
        self.users
            .get(principal_id)
            .is_some_and(|user| user.status.is_active())
    }

    /// Append one audit entry for `actor` at `now_ms`.
    pub(crate) fn audit_event(
        &mut self,
        stamp: &IdentityStamp,
        now_ms: u64,
        event: IdentityEvent,
        target: Option<&str>,
    ) {
        self.audit_detail(stamp, now_ms, event, target, String::new());
    }

    /// [`Self::audit_event`] with a short detail that holds no secret.
    pub(crate) fn audit_detail(
        &mut self,
        stamp: &IdentityStamp,
        now_ms: u64,
        event: IdentityEvent,
        target: Option<&str>,
        detail: String,
    ) {
        self.audit.append(AuditRecord {
            at_ms: now_ms,
            actor: stamp.actor.principal_id.clone(),
            event,
            target: target.map(str::to_string),
            ip_prefix: None,
            detail,
            tenant: stamp.session_tenant.clone(),
            authorization_digest: None,
        });
    }
}
