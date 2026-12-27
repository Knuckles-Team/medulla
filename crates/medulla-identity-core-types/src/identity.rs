//! The engine-owned identity store: principals, credentials, sessions,
//! tokens, second factors, roles, groups, identity providers, audit and
//! the login throttle.
//!
//! EG is the sole durable authority for who a principal is. This module holds
//! the pure data model and the pure transitions of that store: users and their
//! credentials, sessions, one-time tokens, API keys, TOTP and recovery codes,
//! roles, groups, identity providers and their links, the login throttle, the
//! auth-mode singleton, and a bounded hash-chained identity audit trail.
//!
//! Three properties shape it:
//!
//! * **Secrets never reach the store in the clear.** Every password, token and
//!   code is hashed (argon2id for low-entropy secrets, SHA-256 for high-entropy
//!   tokens) or sealed by the engine at the request boundary, before the
//!   request is replicated or logged. The store only compares what the boundary
//!   stamped ([`IdentityStamp`]). No read returns a hash or a sealed secret.
//! * **Pure and deterministic.** Transitions take the clock and every
//!   engine-derived value as arguments, so a replica applying the same command
//!   reaches the same state.
//! * **Class rules are store invariants.** A scope's class (user / domain /
//!   service-only / approver / admin, [`ScopeClass`]) decides who may reach it;
//!   a transition that would break a class rule is refused as a whole.
//!
//! The RBAC projection (`IdentityStore::rbac_projection`) is what the engine
//! writes into its RBAC image in the SAME durable write as the store change.

use serde::{Deserialize, Serialize};

#[allow(missing_docs)] // docs pending: reached across the crate split
pub mod access;
#[allow(missing_docs)] // docs pending: reached across the crate split
pub mod approval_key;
#[allow(missing_docs)] // docs pending: reached across the crate split
pub mod audit;
#[allow(missing_docs)] // docs pending: reached across the crate split
pub mod config;
#[allow(missing_docs)] // docs pending: reached across the crate split
pub mod credentials;
#[allow(missing_docs)] // docs pending: reached across the crate split
pub mod delegation;
#[allow(missing_docs)] // docs pending: reached across the crate split
pub mod model;
#[allow(missing_docs)] // docs pending: reached across the crate split
pub mod ops;
mod ownership;
mod password_policy;
#[allow(missing_docs)] // docs pending: reached across the crate split
pub mod policy_bundle;
#[allow(missing_docs)] // docs pending: reached across the crate split
pub mod projection;
#[allow(missing_docs)] // docs pending: reached across the crate split
pub mod provider_settings;
pub mod relations;
#[allow(missing_docs)] // docs pending: reached across the crate split
pub mod requests;
#[allow(missing_docs)] // docs pending: reached across the crate split
pub mod requests_admin;
#[allow(missing_docs)] // docs pending: reached across the crate split
pub mod requests_provision;
#[allow(missing_docs)] // docs pending: reached across the crate split
pub mod scope;
#[allow(missing_docs)] // docs pending: reached across the crate split
pub mod sql_dump;
#[allow(missing_docs)] // docs pending: reached across the crate split
pub mod stamp;
#[allow(missing_docs)] // docs pending: reached across the crate split
pub mod text;
#[allow(missing_docs)] // docs pending: reached across the crate split
pub mod views;
#[allow(missing_docs)] // docs pending: reached across the crate split
pub mod wire_login;

pub use access::{GroupRecord, IdpConfig, IdpKind, JitPolicy, MappingRule, RoleRecord};
pub use approval_key::{
    ApprovalKeyAttestation, ApprovalKeyBinding, ApprovalKeyLookup, ApprovalKeyPurpose,
    ApprovalKeyRecord, ApprovalKeyRegistration, ApprovalKeyRevocation,
};
pub use audit::{
    AuditRecord, AuditTrail, AuthorizationDigestChange, IdentityAuditEntry, IdentityEvent,
    MAX_IDENTITY_AUDIT_ENTRIES,
};
pub use config::{
    AuthMode, IdentityConfig, LocalFallback, ModeTransition, RegistrationPolicy,
    DEFAULT_PASSWORD_MIN_CHARS, MAX_PASSWORD_CHARS,
};
pub use credentials::{
    AdminResetIssue, ApiKeyAdminIssue, ApiKeyView, IssuerKeyRecord, IssuerKeyRotate, IssuerKeyView,
    MfaChallengeConsume, MfaChallengeIssue, MfaChallengeKind, MfaChallengeRecord, MfaChallengeView,
    ScimClientCreate, ScimClientRecord, ScimClientUpdate, ScimClientUse, ScimClientView,
    SessionHandleRef, ISSUER_KEY_ALGORITHMS, ISSUER_KEY_GRACE_MS, MAX_ISSUER_KEYS,
    MAX_MFA_CHALLENGES, MAX_SCIM_CLIENTS, MFA_CHALLENGE_TTL_MS, SESSION_HANDLE_CHARS,
};
pub use delegation::{
    DelegationEvent, DelegationExtend, DelegationExtensionFacts, DelegationKind, DelegationRecord,
    DelegationRecordWrite, DelegationRunItem, DelegationStanding, DelegationState,
    DELEGATION_MACHINE, MAX_DELEGATION_OPERATIONS, MAX_EXTENSION_APPROVALS,
};

pub use model::{
    ApiKeyRecord, ExternalIdentity, OneTimeToken, PasswordCredential, SessionRecord, TokenPurpose,
    TotpRecord, UserKind, UserRecord, UserStatus, UserStatusEvent, WebauthnRecord,
    USER_STATUS_MACHINE,
};
pub use ops::{
    AccessOp, ConfigOp, CredentialOp, DelegationOp, IdentityOp, IdpOp, MfaOp, OpAuthority, OpMeta,
    SessionOp, TokenOp, UserOp, WireLoginOp, IDENTITY_ADMIN_SCOPE, IDENTITY_AUTHENTICATE_SCOPE,
    IDENTITY_PROVISION_SCOPE, IDENTITY_READ_SCOPE, IDENTITY_SELF_SCOPE,
};
pub use ownership::{
    plan_digest, signals_digest, AppliedSummary, GrantPlanEntry, GraphOwnershipPlanReply,
    GraphOwnershipSignals, InvalidOwnership, OwnershipDisposition, OwnershipRecord, RollbackEntry,
    MAX_OWNERSHIP_RECORDS, MAX_OWNERSHIP_ROLES, MAX_OWNERSHIP_WRITERS, OWNERSHIP_SCHEMA_VERSION,
};
pub use password_policy::check_password;
pub use policy_bundle::{
    lower as lower_policy_bundle, CompiledPolicy, PolicyBundleOp, PolicyBundleScope, PolicyRule,
    PolicyRuleBundle, MAX_POLICY_BUNDLES, MAX_POLICY_RULES, POLICY_BUNDLE_SCHEMA_VERSION,
};
pub use projection::{
    rbac_role_name, PrincipalResolution, RbacProjection, SessionRecordProjection,
};
pub use relations::{SqlRelation, SqlType};
pub use requests::{
    ApiKeyIssue, ApiKeyUse, AssertionRegister, AuthenticateRequest, CreateUserRequest,
    ExternalLogin, InitializeRequest, LinkRequest, LoginStateConsume, LoginStateRegister,
    MfaCodeRequest, MfaEnrollRequest, OneTimeTokenIssue, PasswordChange, PasswordResetIssue,
    PasswordSet, RecoveryCodesSet, SessionTouch, TokenRedeem, UserStatusChange, UserUpdate,
    WebauthnCredential, WebauthnUse,
};
pub use requests_admin::{
    BindingChange, GroupMembershipChange, GroupUpsert, ListQuery, ObjectRef, PolicyUpdate,
    RoleGraphGrant, RoleUpsert, SqlDump, UserRoleChange, WireLoginGrant, WireLoginRevoke, MAX_PAGE,
};
pub use requests_provision::{
    DirectoryGroup, DirectoryGroupQuery, DirectoryGroupRef, ProvisionSubject, ProvisionedQuery,
    ProvisionedUser,
};
pub use scope::{ScopeClass, ScopeClassifier};
pub use sql_dump::{parse_dump, render_dump, DumpRow, MAX_DUMP_BYTES};
pub use stamp::{IdentityActor, IdentityStamp, PasswordCheck, Secret};
pub use text::{
    check_recovery_code, check_token, is_reserved_agent_id, normalize_username,
    validate_principal_id, MIN_RECOVERY_CODE_CHARS, REPLICATION_SLOT_AGENT, RESERVED_AGENT_IDS,
};
pub use views::{
    AuthenticateOutcome, AuthenticateResult, IdentityReply, LoginStateReleased, MfaProvisioning,
    ResetDelivery, SessionLiveness, SessionView, UserView, WebauthnCredentialView,
};
pub use wire_login::{
    default_wire_login_scopes, sha256_verifier, verifier_is_well_formed, WireLoginError,
    WireLoginEvent, WireLoginGranted, WireLoginKind, WireLoginRecord, WireLoginRevoked,
    WireLoginState, DEFAULT_WIRE_LOGIN_SCOPES, MAX_WIRE_LOGIN_SCOPES, REPLICATION_READ_SCOPE,
};

/// The principal id of the built-in bootstrap user (§2.2.3).
pub const BOOTSTRAP_PRINCIPAL: &str = "usr:bootstrap";
/// Built-in group every administrator belongs to.
pub const ADMINISTRATORS_GROUP: &str = "administrators";
/// Built-in approver groups (the only way to hold an approver-class scope).
pub const ELEVATION_APPROVERS_GROUP: &str = "elevation-approvers";
pub const LIVE_ORDER_APPROVERS_GROUP: &str = "live-order-approvers";
/// Approvers of governed schema repairs.
pub const SCHEMA_APPROVERS_GROUP: &str = "schema-approvers";
/// Approvers of governed source-authority changes (MEDULLA-SRC-AUTH-R003).
pub const SOURCE_AUTHORITY_APPROVERS_GROUP: &str = "source-authority-approvers";
/// Built-in roles seeded at initialize.
pub const ADMIN_ROLE: &str = "admin";
pub const USER_ROLE: &str = "user";
pub const ELEVATION_APPROVER_ROLE: &str = "elevation-approver";
pub const LIVE_ORDER_APPROVER_ROLE: &str = "live-order-approver";
pub const SCHEMA_APPROVER_ROLE: &str = "schema-approver";
pub const SOURCE_AUTHORITY_APPROVER_ROLE: &str = "source-authority-approver";
/// Prefix of every RBAC role the store projects, so the projection owns
/// exactly its own roles and never touches one registered by another path.
pub const RBAC_ROLE_PREFIX: &str = "idm:";

/// Most users (all kinds, including deprovisioned) one store holds.
pub const MAX_USERS: usize = 10_000;
/// Most live sessions one principal holds; the oldest is evicted beyond it.
pub const MAX_SESSIONS_PER_USER: usize = 32;
/// Most WebAuthn credentials one principal holds.
pub const MAX_WEBAUTHN_PER_USER: usize = 16;
/// Most live API keys one principal holds.
pub const MAX_API_KEYS_PER_USER: usize = 16;
/// Most outstanding one-time tokens one store holds.
pub const MAX_ONE_TIME_TOKENS: usize = 4_096;
/// Most roles, groups and identity providers.
pub const MAX_ROLES: usize = 512;
pub const MAX_GROUPS: usize = 512;
pub const MAX_IDPS: usize = 32;
/// Most directory groups (all IdPs) one store holds.
pub const MAX_DIRECTORY_GROUPS: usize = 4_096;
/// Largest claim set (bytes of paths and values) one provisioned subject
/// carries.
pub const MAX_PROVISIONED_CLAIM_BYTES: usize = 16 * 1024;
/// Most mapping rules per identity provider.
pub const MAX_MAPPING_RULES: usize = 256;
/// Recovery codes per set.
pub const RECOVERY_CODES_PER_SET: usize = 10;
/// Password history depth (reuse check).
pub const PASSWORD_HISTORY_DEPTH: usize = 5;
/// Longest API-key lifetime (one year).
pub const MAX_API_KEY_LIFETIME_MS: u64 = 365 * 24 * 60 * 60 * 1000;
/// Longest one-time token lifetime (one day); link-claim codes use 10 min.
pub const MAX_ONE_TIME_TOKEN_LIFETIME_MS: u64 = 24 * 60 * 60 * 1000;
/// Longest pre-login state lifetime (ten minutes; MEDULLA-IDENTITY-R750).
pub const MAX_LOGIN_STATE_LIFETIME_MS: u64 = 600_000;
/// Most SAML assertion ids one store remembers; expired ids are dropped first
/// (MEDULLA-IDENTITY-R751).
pub const MAX_ASSERTION_IDS: usize = 16_384;
/// Longest an assertion id is remembered past the moment it was registered (one day).
pub const MAX_ASSERTION_LIFETIME_MS: u64 = 24 * 60 * 60 * 1000;
/// Longest a self-recorded agent-run delegation may live past the moment it is recorded
/// (one day; MEDULLA-IDENTITY-R742.1).
pub const MAX_SELF_DELEGATION_LIFETIME_MS: u64 = 24 * 60 * 60 * 1000;
/// Shortest accepted high-entropy token (caller-generated session ids,
/// one-time tokens, API-key secrets): 32 characters of a URL-safe alphabet.
pub const MIN_TOKEN_CHARS: usize = 32;

medulla_types_contract::closed_error_codes! {
    /// Why an identity operation was refused. Every refusal is typed; none is a
    /// fail-open fallback. Authentication failures are deliberately NOT refusals:
    /// they are an [`AuthenticateOutcome`], uniform for unknown and known users.
    /// A refusal is reported as its wire token alone.
    #[derive(Serialize, Deserialize)]
    #[serde(rename_all = "snake_case")]
    #[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
    pub enum IdentityRefusal {
        /// A field is outside its native bounds.
        InvalidRequest => "IDENTITY_INVALID",
        /// The actor does not hold the exact scope this op needs -- on its
        /// token, or (for a principal the store owns) any longer in the store.
        NotAuthorized => "IDENTITY_NOT_AUTHORIZED",
        /// The store has not been initialized, or was already initialized.
        NotInitialized => "IDENTITY_NOT_INITIALIZED",
        AlreadyInitialized => "IDENTITY_ALREADY_INITIALIZED",
        /// No such user / role / group / identity provider / token / session.
        NotFound => "IDENTITY_NOT_FOUND",
        /// A unique name or id is already taken.
        Collision => "IDENTITY_COLLISION",
        /// A bound (users, sessions, tokens, …) is reached.
        Full => "IDENTITY_FULL",
        /// A class rule would be broken (service-only scope reachable by a
        /// human, approver scope outside its built-in group, …).
        ClassViolation => "IDENTITY_CLASS_VIOLATION",
        /// A scope is not in the scope registry.
        UnknownScope => "IDENTITY_UNKNOWN_SCOPE",
        /// The password policy refused the candidate.
        WeakPassword => "IDENTITY_WEAK_PASSWORD",
        /// The candidate matches one of the last passwords.
        PasswordReused => "IDENTITY_PASSWORD_REUSED",
        /// The current password did not verify.
        BadCredential => "IDENTITY_BAD_CREDENTIAL",
        /// The expected epoch does not match (a concurrent change won).
        EpochConflict => "IDENTITY_EPOCH_CONFLICT",
        /// A mode transition's precondition does not hold.
        PreconditionFailed => "IDENTITY_PRECONDITION_FAILED",
        /// The transition is not in the state machine.
        IllegalTransition => "IDENTITY_ILLEGAL_TRANSITION",
        /// A served transition names `none` as its source or target; only
        /// the offline operator conversion leaves `none`.
        ModeTransitionForbidden => "MODE_TRANSITION_FORBIDDEN",
        /// A built-in object cannot be removed or renamed.
        BuiltIn => "IDENTITY_BUILT_IN",
        /// The boundary did not stamp what this op needs (defense in depth: a
        /// replicated command without its stamp, or a stamp of the wrong kind).
        Unstamped => "IDENTITY_UNSTAMPED",
        /// The credential changed after the boundary verified a candidate
        /// against it (it was replaced, or the principal's sessions were
        /// revoked). The verdict is void and nothing was applied; the caller
        /// submits the candidate again.
        StaleCredential => "IDENTITY_STALE_CREDENTIAL",
        /// The token was already used, has expired, or was revoked.
        TokenSpent => "IDENTITY_TOKEN_SPENT",
        /// A WebAuthn counter did not move forward (a cloned authenticator).
        Replay => "IDENTITY_REPLAY",
        /// A TOTP code's time step was already accepted (MEDULLA-IDENTITY-R741).
        MfaCodeReplayed => "MFA_CODE_REPLAYED",
        /// The code does not match the engine-held secret (MEDULLA-IDENTITY-R741).
        MfaCodeInvalid => "MFA_CODE_INVALID",
        /// Too many failed codes for the principal; try again at `retry_at_ms`
        /// (MEDULLA-IDENTITY-R741).
        MfaLocked => "MFA_LOCKED",
        /// The principal holds no TOTP enrolment this op can act on (MEDULLA-IDENTITY-R741).
        MfaEnrollmentRequired => "MFA_ENROLLMENT_REQUIRED",
        /// The principal's kind does not allow this (e.g. an API key for a
        /// service-only scope held by a human).
        KindMismatch => "IDENTITY_KIND_MISMATCH",
        /// A liveness check named a session reference the store does not hold,
        /// or one outside the caller's deployment tenant.
        SessionReferenceUnknown => "SESSION_REFERENCE_UNKNOWN",
        /// A session fact minted under an older mode epoch is presented after
        /// the commit that bumped the stored epoch (MEDULLA-IDENTITY-R003.6);
        /// admission refuses it, and the existing authentication path reports
        /// `AUTHENTICATION_REQUIRED` for it on the wire.
        SessionEpochStale => "SESSION_EPOCH_STALE",
        /// A policy bundle is bound to a scope that already holds a different bundle
        /// (MEDULLA-IDENTITY-R702); unbind it first.
        PolicyScopeBound => "POLICY_SCOPE_BOUND",
        /// A policy bundle would give its binding actor an `Admin` grant through a group
        /// that contains that actor (MEDULLA-IDENTITY-R702).
        PolicySelfAuthorization => "POLICY_SELF_AUTHORIZATION",
        /// A wire login grant names an existing login with a different principal, kind or
        /// verifier (MEDULLA-ENGINE-PARITY-R007.4).
        WireLoginExists => "WIRE_LOGIN_EXISTS",
        /// A wire login revoke names no login (MEDULLA-ENGINE-PARITY-R007.4).
        WireLoginUnknown => "WIRE_LOGIN_UNKNOWN",
        /// An ownership plan or rollback would leave the policy with no administrator
        /// (MEDULLA-IDENTITY-R700.4).
        OwnershipLastAdmin => "OWNERSHIP_LAST_ADMIN",
        /// An ownership plan grants a role the principal does not hold and that is not one of
        /// the plan's own three graph roles (MEDULLA-IDENTITY-R700.4).
        OwnershipWidensTenant => "OWNERSHIP_WIDENS_TENANT",
        /// An ownership apply cannot store its rollback record, or a rollback names no live
        /// record (MEDULLA-IDENTITY-R700.4).
        OwnershipNoRollback => "OWNERSHIP_NO_ROLLBACK",
        /// A self-recorded agent-run delegation names a principal other than the verified
        /// caller, or the caller acts through a delegation (MEDULLA-IDENTITY-R742.1).
        DelegationNotSelf => "IDENTITY_DELEGATION_NOT_SELF",
        /// A self-recorded delegation names an operation the caller does not hold now
        /// (MEDULLA-IDENTITY-R742.1).
        DelegationExceedsGrants => "IDENTITY_DELEGATION_EXCEEDS_GRANTS",
        /// A self-recorded delegation expires later than the bounded lifetime allows
        /// (MEDULLA-IDENTITY-R742.1).
        DelegationTooLong => "IDENTITY_DELEGATION_TOO_LONG",
        /// A self-recorded delegation names a tenant other than the caller's session tenant
        /// (MEDULLA-IDENTITY-R742.1).
        DelegationTenantMismatch => "IDENTITY_DELEGATION_TENANT_MISMATCH",
        /// The delegation whose end is to move ended, is unknown or is not the one the request
        /// acts under (MEDULLA-IDENTITY-R742.5).
        DelegationInvalid => "DELEGATION_INVALID",
    }
}

impl std::error::Error for IdentityRefusal {}

#[cfg(test)]
mod tests;
