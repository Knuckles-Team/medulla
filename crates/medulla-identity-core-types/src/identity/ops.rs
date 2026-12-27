//! The `Method::Identity` operation family: the identity store's ops.
//!
//! Grouped into nine families so each dispatcher stays a small exhaustive
//! match. On the wire an op is one object carrying both tags:
//! `{"family": "user", "op": "create", "request": {...}}`.
//!
//! Authority is EXACT-scope only (`identity:*` is never implied by `kg:admin`
//! or `*`): see [`OpAuthority`].

use serde::{Deserialize, Serialize};

use super::access::IdpConfig;
use super::approval_key::{ApprovalKeyLookup, ApprovalKeyRegistration, ApprovalKeyRevocation};
use super::config::ModeTransition;
use super::delegation::{DelegationExtend, DelegationRecordWrite};
use super::policy_bundle::PolicyBundleOp;
use super::requests::{
    ApiKeyIssue, ApiKeyUse, AuthenticateRequest, CreateUserRequest, ExternalLogin,
    InitializeRequest, LinkRequest, MfaCodeRequest, MfaEnrollRequest, OneTimeTokenIssue,
    PasswordChange, PasswordResetIssue, PasswordSet, RecoveryCodesSet, SessionTouch, TokenRedeem,
    UserStatusChange, UserUpdate, WebauthnCredential, WebauthnUse,
};
use super::requests_admin::{
    GroupMembershipChange, GroupUpsert, ListQuery, ObjectRef, PolicyUpdate, RoleUpsert, SqlDump,
    UserRoleChange, WireLoginGrant, WireLoginRevoke,
};
use super::requests_provision::{
    DirectoryGroup, DirectoryGroupQuery, DirectoryGroupRef, ProvisionSubject, ProvisionedQuery,
};

/// Administer identity: users, roles, groups, IdPs, policy, mode.
pub const IDENTITY_ADMIN_SCOPE: &str = "identity:admin";
/// Read the redacted identity directory and audit trail.
pub const IDENTITY_READ_SCOPE: &str = "identity:read";
/// The identity broker (graph-os): sign-ins, sessions, token redemption.
pub const IDENTITY_AUTHENTICATE_SCOPE: &str = "identity:authenticate";
/// A principal managing its own credentials and second factors.
pub const IDENTITY_SELF_SCOPE: &str = "identity:self";
/// Directory provisioning (SCIM), bound to one `kind=scim` IdP.
pub const IDENTITY_PROVISION_SCOPE: &str = "identity:provision";
/// Write the work items a run works on.
const WORK_WRITE_SCOPE: &str = "work:write";

/// Which exact scope an op needs.
///
/// Every op that carries a caller-generated high-entropy secret (a session
/// id, a one-time token, an API-key secret, a TOTP secret, recovery codes)
/// is a BROKER op: only `identity:authenticate` (service-only) may submit
/// one, and the engine enforces the entropy floor on it. When such an op acts
/// for a person (issuing a reset token, enrolling a factor) the person is
/// proven by a live session in this store, not by a claim.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OpAuthority {
    /// `identity:admin`, direct (undelegated) actor.
    Admin,
    /// `identity:read` or `identity:admin`.
    Read,
    /// `identity:authenticate` (the broker).
    Broker,
    /// `identity:self`, acting on the actor's own principal.
    SelfService,
    /// `identity:authenticate` or `identity:admin`, and only while the store
    /// is uninitialized.
    FirstRun,
    /// The IdP directory: `identity:read` / `identity:admin`, or the broker
    /// (the sign-in page lists the enabled IdPs; an IdP record holds no
    /// secret, only `secret_ref`).
    Directory,
    /// `identity:provision` (SCIM) or `identity:authenticate` (the broker is
    /// the LDAP client), direct actor. The op is further bound to one IdP:
    /// a provisioner only to the `kind=scim` IdP whose
    /// `config_json.provisioner` names it, the broker only to `kind=ldap`.
    Provision,
    /// `identity:self` acting on its own principal, or `identity:admin`
    /// (direct) acting on anyone's.
    SelfOrAdmin,
    /// The agent-run delegation the request acts under, on itself. The store compares the two.
    OwnRun,
}

impl OpAuthority {
    /// The scope the ledger names for this authority (the first of
    /// [`OpAuthority::scopes`]).
    pub fn scope(self) -> &'static str {
        self.scopes()[0]
    }

    /// Every exact scope that satisfies this authority. The store's check
    /// and the request boundary's ledger check both read this one list.
    pub fn scopes(self) -> &'static [&'static str] {
        match self {
            Self::Admin => &[IDENTITY_ADMIN_SCOPE],
            Self::Read => &[IDENTITY_READ_SCOPE, IDENTITY_ADMIN_SCOPE],
            Self::Broker => &[IDENTITY_AUTHENTICATE_SCOPE],
            Self::FirstRun => &[IDENTITY_AUTHENTICATE_SCOPE, IDENTITY_ADMIN_SCOPE],
            Self::SelfService => &[IDENTITY_SELF_SCOPE],
            Self::Directory => &[
                IDENTITY_READ_SCOPE,
                IDENTITY_ADMIN_SCOPE,
                IDENTITY_AUTHENTICATE_SCOPE,
            ],
            Self::Provision => &[IDENTITY_PROVISION_SCOPE, IDENTITY_AUTHENTICATE_SCOPE],
            Self::SelfOrAdmin => &[IDENTITY_SELF_SCOPE, IDENTITY_ADMIN_SCOPE],
            Self::OwnRun => &[WORK_WRITE_SCOPE],
        }
    }

    /// Whether a delegated actor is refused outright.
    pub fn direct_only(self) -> bool {
        matches!(self, Self::Admin | Self::FirstRun | Self::Provision)
    }
}

/// An op's static facts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OpMeta {
    pub name: &'static str,
    pub mutates: bool,
    pub authority: OpAuthority,
}

const fn meta(name: &'static str, mutates: bool, authority: OpAuthority) -> OpMeta {
    OpMeta {
        name,
        mutates,
        authority,
    }
}

/// Mode singleton, policy and the audit trail.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub enum ConfigOp {
    Initialize {
        request: InitializeRequest,
    },
    Transition {
        request: ModeTransition,
    },
    UpdatePolicy {
        request: PolicyUpdate,
    },
    Get,
    Audit {
        request: ListQuery,
    },
    /// The redacted Postgres dump of the store (backup / migration).
    ExportSql,
    /// Merge a dump produced by `export_sql` (restore / migration).
    ImportSql {
        request: SqlDump,
    },
    /// Register or repair the engine's System identity AFTER the one-time
    /// System bootstrap (recovery: the System identity lost or replaced).
    /// Exact direct `identity:admin`; the engine sets the named agent's role
    /// to System and keeps its teams and roles -- nothing else is replaced.
    RepairSystemIdentity {
        request: ObjectRef,
    },
}

/// Principals.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub enum UserOp {
    Create {
        request: CreateUserRequest,
    },
    Update {
        request: UserUpdate,
    },
    SetStatus {
        request: UserStatusChange,
    },
    Unlock {
        request: ObjectRef,
    },
    Get {
        request: ObjectRef,
    },
    List {
        request: ListQuery,
    },
    /// Effective roles, groups and scopes of one principal: what the local
    /// issuer puts in a token.
    Resolve {
        request: ObjectRef,
    },
}

/// Passwords and sign-in.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub enum CredentialOp {
    RegisterApprovalKey {
        request: ApprovalKeyRegistration,
    },
    InspectApprovalKey {
        request: ApprovalKeyLookup,
    },
    RevokeApprovalKey {
        request: ApprovalKeyRevocation,
    },
    SetPassword {
        request: PasswordSet,
    },
    ChangePassword {
        request: PasswordChange,
    },
    Authenticate {
        request: AuthenticateRequest,
    },
    ExternalLogin {
        request: ExternalLogin,
    },
    /// `none` mode only: a session for the bootstrap principal.
    BootstrapSession {
        request: SessionTouch,
    },
}

/// Server-side sessions.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub enum SessionOp {
    /// Inspect original durable session facts without refreshing or issuing authority.
    InspectReference {
        session_ref: String,
        tenant: String,
    },
    /// Report whether a session reference is live, revoked, expired or not
    /// session-bound, from stored state only; never touches the session.
    Liveness {
        session_ref: String,
        tenant: String,
    },
    /// Extend idle expiry within the original absolute lifetime using a global authority CAS.
    RenewReference {
        session_ref: String,
        tenant: String,
        expected_authority_revision: u64,
        expected_scopes: std::collections::BTreeSet<String>,
    },
    /// Touch a live session and answer its principal's resolution.
    Resolve {
        request: SessionTouch,
    },
    Revoke {
        request: SessionTouch,
    },
    RevokeAll {
        request: ObjectRef,
    },
    List {
        request: ObjectRef,
    },
    /// Revoke one session by the handle a listing shows (MEDULLA-IDENTITY-R731).
    RevokeByHandle {
        request: super::credentials::SessionHandleRef,
    },
}

/// One-time tokens and API keys.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub enum TokenOp {
    IssueOneTime {
        request: OneTimeTokenIssue,
    },
    RedeemOneTime {
        request: TokenRedeem,
    },
    IssueApiKey {
        request: ApiKeyIssue,
    },
    VerifyApiKey {
        request: ApiKeyUse,
    },
    RevokeApiKey {
        request: ObjectRef,
    },
    /// A signed-out user's reset link (uniform answer, throttled).
    IssuePasswordReset {
        request: PasswordResetIssue,
    },
    /// The API keys of one principal, without secrets (MEDULLA-IDENTITY-R730).
    ListApiKeys {
        request: ObjectRef,
    },
    /// An administrator's direct API-key issue, with no session token (MEDULLA-IDENTITY-R730).
    IssueApiKeyAdmin {
        request: super::credentials::ApiKeyAdminIssue,
    },
    /// The issuer key ring: every key still published (MEDULLA-IDENTITY-R732).
    ReadIssuerKeys,
    /// Register a new active issuer key and retire the previous one (MEDULLA-IDENTITY-R732).
    RotateIssuerKey {
        request: super::credentials::IssuerKeyRotate,
    },
    /// Create one SCIM client credential (MEDULLA-IDENTITY-R733).
    CreateScimClient {
        request: super::credentials::ScimClientCreate,
    },
    /// Every SCIM client credential, without secrets (MEDULLA-IDENTITY-R733).
    ListScimClients,
    /// One SCIM client credential, without its secret (MEDULLA-IDENTITY-R733).
    GetScimClient {
        request: ObjectRef,
    },
    /// Change a SCIM client's label, secret or lifetime (MEDULLA-IDENTITY-R733).
    UpdateScimClient {
        request: super::credentials::ScimClientUpdate,
    },
    /// Delete one SCIM client credential (MEDULLA-IDENTITY-R733).
    DeleteScimClient {
        request: ObjectRef,
    },
    /// Check a SCIM client's presented secret against the stored hash. An unknown client,
    /// a wrong secret and an expired client answer identically (MEDULLA-IDENTITY-R733).
    VerifyScimClient {
        request: super::credentials::ScimClientUse,
    },
    /// An administrator's one-time reset token for a principal (MEDULLA-IDENTITY-R734).
    /// Hold the pre-login state of one OIDC sign-in (MEDULLA-IDENTITY-R750).
    RegisterLoginState {
        request: super::requests::LoginStateRegister,
    },
    /// Spend that state once and answer its nonce and PKCE verifier (MEDULLA-IDENTITY-R750).
    ConsumeLoginState {
        request: super::requests::LoginStateConsume,
    },
    /// Remember one SAML assertion id; a second registration is a replay (MEDULLA-IDENTITY-R751).
    RegisterAssertion {
        request: super::requests::AssertionRegister,
    },
    IssueAdminReset {
        request: super::credentials::AdminResetIssue,
    },
}

/// Second factors: TOTP, recovery codes and WebAuthn.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub enum MfaOp {
    /// Generate and seal the TOTP secret engine-side; the reply carries the provisioning URI once
    /// (MEDULLA-IDENTITY-R741).
    Enroll {
        request: MfaEnrollRequest,
    },
    /// Activate the enrolment with a first valid code.
    Confirm {
        request: MfaCodeRequest,
    },
    /// Step the session up with a valid code.
    Verify {
        request: MfaCodeRequest,
    },
    /// Remove the confirmed factor; needs a fresh code.
    Disable {
        request: MfaCodeRequest,
    },
    SetRecoveryCodes {
        request: RecoveryCodesSet,
    },
    ConsumeRecoveryCode {
        request: SessionTouch,
    },
    RegisterWebauthn {
        request: WebauthnCredential,
    },
    /// The credentials of the session's principal (a pending session too:
    /// the broker needs them to verify the assertion that completes it).
    WebauthnCredentials {
        request: SessionTouch,
    },
    VerifyWebauthn {
        request: WebauthnUse,
    },
    /// Remove one credential by id: its owner, or an administrator.
    RemoveWebauthn {
        request: ObjectRef,
    },
    /// Store one enrollment or WebAuthn challenge for the session's principal
    /// (MEDULLA-IDENTITY-R735).
    IssueChallenge {
        request: super::credentials::MfaChallengeIssue,
    },
    /// Spend the stored challenge exactly once (MEDULLA-IDENTITY-R735).
    ConsumeChallenge {
        request: super::credentials::MfaChallengeConsume,
    },
}

/// Roles, groups and bindings.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub enum AccessOp {
    UpsertRole { request: RoleUpsert },
    RemoveRole { request: ObjectRef },
    UpsertGroup { request: GroupUpsert },
    RemoveGroup { request: ObjectRef },
    ChangeMembership { request: GroupMembershipChange },
    ChangeUserRole { request: UserRoleChange },
    ListRoles,
    ListGroups,
}

/// Identity providers and subject links.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub enum IdpOp {
    Upsert {
        request: IdpConfig,
    },
    Remove {
        request: ObjectRef,
    },
    Link {
        request: LinkRequest,
    },
    Unlink {
        request: LinkRequest,
    },
    /// Read the principal an `(idp_id, subject)` link names (MEDULLA-IDENTITY-R752); the
    /// request's `principal_id` is ignored. An unlinked subject and an unknown IdP answer alike.
    ResolveLink {
        request: LinkRequest,
    },
    List,
    /// Directory provisioning (SCIM `Users`, LDAP sync).
    Provision {
        request: ProvisionSubject,
    },
    ListProvisioned {
        request: ProvisionedQuery,
    },
    /// Directory groups (SCIM `Groups`, LDAP groups).
    ProvisionGroup {
        request: DirectoryGroup,
    },
    RemoveDirectoryGroup {
        request: DirectoryGroupRef,
    },
    ListDirectoryGroups {
        request: DirectoryGroupQuery,
    },
}

/// Evaluate `$body` with `$op` bound to the op of whichever family
/// `$identity_op` holds. The one exhaustive list of the families: a family
/// added to [`IdentityOp`] fails to compile here until it is handled.
macro_rules! in_family {
    ($identity_op:expr, $op:ident => $body:expr) => {
        match $identity_op {
            IdentityOp::Config($op) => $body,
            IdentityOp::User($op) => $body,
            IdentityOp::Credential($op) => $body,
            IdentityOp::Session($op) => $body,
            IdentityOp::Token($op) => $body,
            IdentityOp::Mfa($op) => $body,
            IdentityOp::Access($op) => $body,
            IdentityOp::Idp($op) => $body,
            IdentityOp::Delegation($op) => $body,
            IdentityOp::Policy($op) => $body,
            IdentityOp::WireLogin($op) => $body,
        }
    };
}

/// Every identity operation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "family", rename_all = "snake_case")]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub enum IdentityOp {
    Config(ConfigOp),
    User(UserOp),
    Credential(CredentialOp),
    Session(SessionOp),
    Token(TokenOp),
    Mfa(MfaOp),
    Access(AccessOp),
    Idp(IdpOp),
    Delegation(DelegationOp),
    /// Policy rule bundles (MEDULLA-IDENTITY-R702).
    Policy(PolicyBundleOp),
    /// Outside SQL client identities (MEDULLA-ENGINE-PARITY-R007.4).
    WireLogin(WireLoginOp),
}

impl IdentityOp {
    /// The op's static facts.
    pub fn meta(&self) -> OpMeta {
        in_family!(self, op => op.meta())
    }

    pub fn is_mutation(&self) -> bool {
        self.meta().mutates
    }

    /// The capability-ledger action (the scope the op's authority names).
    pub fn authz_action(&self) -> &'static str {
        self.meta().authority.scope()
    }

    pub fn name(&self) -> &'static str {
        self.meta().name
    }
}

/// Wire logins: the identity-store records that map one SQL-wire login to one principal
/// (MEDULLA-ENGINE-PARITY-R007.4).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub enum WireLoginOp {
    Grant { request: WireLoginGrant },
    Revoke { request: WireLoginRevoke },
}

impl WireLoginOp {
    fn meta(&self) -> OpMeta {
        match self {
            Self::Grant { .. } => meta("grant_wire_login", true, OpAuthority::Admin),
            Self::Revoke { .. } => meta("revoke_wire_login", true, OpAuthority::Admin),
        }
    }
}

impl PolicyBundleOp {
    fn meta(&self) -> OpMeta {
        match self {
            Self::Validate { .. } => meta("validate_policy", false, OpAuthority::Admin),
            Self::Bind { .. } => meta("bind_policy", true, OpAuthority::Admin),
            Self::Unbind { .. } => meta("unbind_policy", true, OpAuthority::Admin),
        }
    }
}

impl ConfigOp {
    fn meta(&self) -> OpMeta {
        match self {
            Self::Initialize { .. } => meta("initialize", true, OpAuthority::FirstRun),
            Self::Transition { .. } => meta("transition", true, OpAuthority::Admin),
            Self::UpdatePolicy { .. } => meta("update_policy", true, OpAuthority::Admin),
            Self::Get => meta("get_config", false, OpAuthority::Broker),
            Self::Audit { .. } => meta("audit", false, OpAuthority::Read),
            Self::ExportSql => meta("export_sql", false, OpAuthority::Read),
            Self::ImportSql { .. } => meta("import_sql", true, OpAuthority::Admin),
            Self::RepairSystemIdentity { .. } => {
                meta("repair_system_identity", true, OpAuthority::Admin)
            }
        }
    }
}

impl UserOp {
    fn meta(&self) -> OpMeta {
        match self {
            Self::Create { .. } => meta("create_user", true, OpAuthority::Admin),
            Self::Update { .. } => meta("update_user", true, OpAuthority::Admin),
            Self::SetStatus { .. } => meta("set_user_status", true, OpAuthority::Admin),
            Self::Unlock { .. } => meta("unlock_user", true, OpAuthority::Admin),
            Self::Get { .. } => meta("get_user", false, OpAuthority::Read),
            Self::List { .. } => meta("list_users", false, OpAuthority::Read),
            Self::Resolve { .. } => meta("resolve_principal", false, OpAuthority::Broker),
        }
    }
}

impl CredentialOp {
    fn meta(&self) -> OpMeta {
        match self {
            Self::RegisterApprovalKey { .. } => {
                meta("register_approval_key", true, OpAuthority::Broker)
            }
            Self::InspectApprovalKey { .. } => {
                meta("inspect_approval_key", false, OpAuthority::Broker)
            }
            Self::RevokeApprovalKey { .. } => {
                meta("revoke_approval_key", true, OpAuthority::Broker)
            }
            Self::SetPassword { .. } => meta("set_password", true, OpAuthority::Admin),
            Self::ChangePassword { .. } => meta("change_password", true, OpAuthority::SelfService),
            Self::Authenticate { .. } => meta("authenticate", true, OpAuthority::Broker),
            Self::ExternalLogin { .. } => meta("external_login", true, OpAuthority::Broker),
            Self::BootstrapSession { .. } => meta("bootstrap_session", true, OpAuthority::Broker),
        }
    }
}

impl SessionOp {
    fn meta(&self) -> OpMeta {
        match self {
            Self::Resolve { request } => meta(
                "resolve_session",
                request.refresh.unwrap_or(true),
                OpAuthority::Broker,
            ),
            Self::InspectReference { .. } => {
                meta("inspect_session_reference", false, OpAuthority::SelfService)
            }
            Self::Liveness { .. } => meta("session_liveness", false, OpAuthority::Broker),
            Self::RenewReference { .. } => {
                meta("renew_session_reference", true, OpAuthority::SelfService)
            }
            Self::Revoke { .. } => meta("revoke_session", true, OpAuthority::Broker),
            Self::RevokeAll { .. } => meta("revoke_user_sessions", true, OpAuthority::Admin),
            Self::List { .. } => meta("list_sessions", false, OpAuthority::Read),
            Self::RevokeByHandle { .. } => {
                meta("revoke_session_by_handle", true, OpAuthority::Admin)
            }
        }
    }
}

impl TokenOp {
    fn meta(&self) -> OpMeta {
        match self {
            Self::IssueOneTime { .. } => meta("issue_one_time_token", true, OpAuthority::Broker),
            Self::RedeemOneTime { .. } => meta("redeem_one_time_token", true, OpAuthority::Broker),
            Self::IssueApiKey { .. } => meta("issue_api_key", true, OpAuthority::Broker),
            Self::VerifyApiKey { .. } => meta("verify_api_key", true, OpAuthority::Broker),
            Self::RevokeApiKey { .. } => meta("revoke_api_key", true, OpAuthority::Admin),
            Self::IssuePasswordReset { .. } => {
                meta("issue_password_reset", true, OpAuthority::Broker)
            }
            Self::ListApiKeys { .. } => meta("list_api_keys", false, OpAuthority::Read),
            Self::IssueApiKeyAdmin { .. } => meta("issue_api_key_admin", true, OpAuthority::Admin),
            Self::ReadIssuerKeys => meta("read_issuer_keys", false, OpAuthority::Directory),
            Self::RotateIssuerKey { .. } => meta("rotate_issuer_key", true, OpAuthority::Admin),
            Self::CreateScimClient { .. } => meta("create_scim_client", true, OpAuthority::Admin),
            Self::ListScimClients => meta("list_scim_clients", false, OpAuthority::Read),
            Self::GetScimClient { .. } => meta("get_scim_client", false, OpAuthority::Read),
            Self::UpdateScimClient { .. } => meta("update_scim_client", true, OpAuthority::Admin),
            Self::DeleteScimClient { .. } => meta("delete_scim_client", true, OpAuthority::Admin),
            Self::VerifyScimClient { .. } => meta("verify_scim_client", false, OpAuthority::Broker),
            Self::IssueAdminReset { .. } => meta("issue_admin_reset", true, OpAuthority::Admin),
            Self::RegisterLoginState { .. } => {
                meta("register_login_state", true, OpAuthority::Broker)
            }
            Self::ConsumeLoginState { .. } => {
                meta("consume_login_state", true, OpAuthority::Broker)
            }
            Self::RegisterAssertion { .. } => meta("register_assertion", true, OpAuthority::Broker),
        }
    }
}

impl MfaOp {
    fn meta(&self) -> OpMeta {
        match self {
            Self::Enroll { .. } => meta("enroll_mfa", true, OpAuthority::Broker),
            Self::Confirm { .. } => meta("confirm_mfa", true, OpAuthority::Broker),
            Self::Verify { .. } => meta("verify_mfa", true, OpAuthority::Broker),
            Self::Disable { .. } => meta("disable_mfa", true, OpAuthority::Broker),
            Self::SetRecoveryCodes { .. } => meta("set_recovery_codes", true, OpAuthority::Broker),
            Self::ConsumeRecoveryCode { .. } => {
                meta("consume_recovery_code", true, OpAuthority::Broker)
            }
            Self::RegisterWebauthn { .. } => meta("register_webauthn", true, OpAuthority::Broker),
            Self::WebauthnCredentials { .. } => {
                meta("webauthn_credentials", false, OpAuthority::Broker)
            }
            Self::VerifyWebauthn { .. } => meta("verify_webauthn", true, OpAuthority::Broker),
            Self::RemoveWebauthn { .. } => meta("remove_webauthn", true, OpAuthority::SelfOrAdmin),
            Self::IssueChallenge { .. } => meta("issue_mfa_challenge", true, OpAuthority::Broker),
            Self::ConsumeChallenge { .. } => {
                meta("consume_mfa_challenge", true, OpAuthority::Broker)
            }
        }
    }
}

impl AccessOp {
    fn meta(&self) -> OpMeta {
        match self {
            Self::UpsertRole { .. } => meta("upsert_role", true, OpAuthority::Admin),
            Self::RemoveRole { .. } => meta("remove_role", true, OpAuthority::Admin),
            Self::UpsertGroup { .. } => meta("upsert_group", true, OpAuthority::Admin),
            Self::RemoveGroup { .. } => meta("remove_group", true, OpAuthority::Admin),
            Self::ChangeMembership { .. } => {
                meta("change_group_membership", true, OpAuthority::Admin)
            }
            Self::ChangeUserRole { .. } => meta("change_user_role", true, OpAuthority::Admin),
            Self::ListRoles => meta("list_roles", false, OpAuthority::Read),
            Self::ListGroups => meta("list_groups", false, OpAuthority::Read),
        }
    }
}

/// WorkItem delegation records (MEDULLA-IDENTITY-R701).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub enum DelegationOp {
    Record { request: DelegationRecordWrite },
    Revoke { request: ObjectRef },
    Extend { request: DelegationExtend },
}

impl DelegationOp {
    fn meta(&self) -> OpMeta {
        match self {
            Self::Record { .. } => meta("record_delegation", true, OpAuthority::SelfOrAdmin),
            Self::Revoke { .. } => meta("revoke_delegation", true, OpAuthority::Admin),
            Self::Extend { .. } => meta("extend_run_delegation", true, OpAuthority::OwnRun),
        }
    }
}

impl IdpOp {
    fn meta(&self) -> OpMeta {
        match self {
            Self::Upsert { .. } => meta("upsert_idp", true, OpAuthority::Admin),
            Self::Remove { .. } => meta("remove_idp", true, OpAuthority::Admin),
            Self::Link { .. } => meta("link_identity", true, OpAuthority::Admin),
            Self::Unlink { .. } => meta("unlink_identity", true, OpAuthority::Admin),
            Self::ResolveLink { .. } => meta("resolve_link", false, OpAuthority::Read),
            Self::List => meta("list_idps", false, OpAuthority::Directory),
            Self::Provision { .. } => meta("provision", true, OpAuthority::Provision),
            Self::ListProvisioned { .. } => meta("list_provisioned", false, OpAuthority::Provision),
            Self::ProvisionGroup { .. } => meta("provision_group", true, OpAuthority::Provision),
            Self::RemoveDirectoryGroup { .. } => {
                meta("remove_directory_group", true, OpAuthority::Provision)
            }
            Self::ListDirectoryGroups { .. } => {
                meta("list_directory_groups", false, OpAuthority::Provision)
            }
        }
    }
}
