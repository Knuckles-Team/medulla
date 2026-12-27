//! What a reader sees. Every view is REDACTED by construction: it is built
//! field by field from a record and has no field that could hold a password
//! hash, a token hash or a sealed secret.

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

use super::access::{GroupRecord, IdpConfig, RoleRecord};
use super::audit::IdentityAuditEntry;
use super::config::IdentityConfig;
use super::model::{SessionRecord, UserKind, UserRecord, UserStatus};
use super::projection::PrincipalResolution;
use super::requests_provision::{DirectoryGroup, ProvisionedUser};

/// A principal without credentials.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct UserView {
    /// The store's stable key (never the mutable, normalized `username`).
    pub principal_id: String,
    pub username: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub display_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub email: Option<String>,
    /// Whether this is the engine's built-in bootstrap principal.
    pub is_bootstrap: bool,
    pub kind: UserKind,
    pub status: UserStatus,
    pub source: String,
    pub roles: BTreeSet<String>,
    pub has_password: bool,
    pub totp_enrolled: bool,
    pub recovery_codes_left: usize,
    pub created_at_ms: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_login_at_ms: Option<u64>,
    /// What a session of this principal would be issued with now (MEDULLA-IDENTITY-R781.1).
    /// Only `get_user` answers it, and only for a principal that may sign in. It proves nothing:
    /// no credential was shown, and it is no session.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub standing: Option<UserStanding>,
}

/// The rights that follow now for one principal, from the function a session is issued from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct UserStanding {
    /// The effective roles: its own, those of its groups and those of its provider links.
    pub roles: BTreeSet<String>,
    /// The groups it belongs to.
    pub groups: BTreeSet<String>,
    /// The registered scopes of these roles.
    pub scopes: BTreeSet<String>,
    /// A group of it requires a second factor.
    pub mfa_required: bool,
    /// It has a confirmed second factor.
    pub mfa_enrolled: bool,
}

/// One page of `list_holders` (MEDULLA-IDENTITY-R782).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct HolderPage {
    pub holders: Vec<HolderView>,
    /// The `after` of the next page; absent on the last one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next: Option<String>,
}

/// A principal that would hold the asked right or role in a session issued now.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct HolderView {
    pub principal_id: String,
    pub username: String,
    pub display_name: Option<String>,
    pub kind: UserKind,
    /// Every way it holds it, never empty.
    pub ways: BTreeSet<HolderWay>,
}

/// One way to a right or a role.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct HolderWay {
    /// The role that carries it.
    pub role: String,
    pub from: HolderSource,
    /// The role does not name the right: it carries `kg:admin`, which stands in for it.
    pub administrator: bool,
}

/// Where a principal has a role from.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub enum HolderSource {
    /// It was given the role itself.
    Own,
    /// A group it belongs to has the role.
    Group(String),
    /// A link to this identity provider maps to the role.
    Provider(String),
}

impl UserView {
    /// Redact a stored principal. The record and the credential facts are
    /// taken apart field by field, so a field added to either is a compile
    /// error here until someone decides whether a reader may see it.
    pub fn of(user: &UserRecord, factors: CredentialFacts) -> Self {
        let UserRecord {
            principal_id,
            username,
            display_name,
            email,
            kind,
            status,
            is_bootstrap,
            source,
            roles,
            created_at_ms,
            disabled_at_ms: _,
            last_login_at_ms,
        } = user.clone();
        let CredentialFacts {
            has_password,
            totp_enrolled,
            recovery_codes_left,
        } = factors;
        Self {
            principal_id,
            username,
            display_name,
            email,
            kind,
            status,
            is_bootstrap,
            source,
            roles,
            has_password,
            totp_enrolled,
            recovery_codes_left,
            created_at_ms,
            last_login_at_ms,
            standing: None,
        }
    }
}

/// Which credentials a principal has, without any of their material.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct CredentialFacts {
    /// The principal has a stored password hash.
    pub has_password: bool,
    /// The principal has a confirmed TOTP enrollment.
    pub totp_enrolled: bool,
    /// How many unused recovery codes the principal holds.
    pub recovery_codes_left: usize,
}

/// A session without its id or id hash. `handle` is a short, one-way
/// prefix an operator can use to tell sessions apart.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct SessionView {
    pub handle: String,
    pub principal_id: String,
    pub created_at_ms: u64,
    pub last_seen_at_ms: u64,
    pub idle_expires_at_ms: u64,
    pub absolute_expires_at_ms: u64,
    pub auth_methods: Vec<String>,
    pub mfa_pending: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ip_prefix: Option<String>,
    pub revoked: bool,
}

/// The handle a session listing shows: the first characters of a re-hash of the session hash.
/// It names a session for revocation and grants nothing.
pub fn session_handle(session_hash: &str) -> String {
    let handle = super::text::digest_hex(b"eg/identity-session-handle/v1\0", session_hash);
    handle[..super::credentials::SESSION_HANDLE_CHARS].to_string()
}

impl SessionView {
    /// The reader-facing view of a stored session: its opaque handle, never the stored hash.
    pub fn of(session: &SessionRecord) -> Self {
        Self {
            handle: session_handle(&session.session_hash),
            principal_id: session.principal_id.clone(),
            created_at_ms: session.created_at_ms,
            last_seen_at_ms: session.last_seen_at_ms,
            idle_expires_at_ms: session.idle_expires_at_ms,
            absolute_expires_at_ms: session.absolute_expires_at_ms,
            auth_methods: session.auth_methods.clone(),
            mfa_pending: session.mfa_pending,
            ip_prefix: session.ip_prefix.clone(),
            revoked: session.revoked_at_ms.is_some(),
        }
    }
}

/// How a sign-in resolved. Unknown user, wrong password and disabled
/// account all answer `bad`: a caller cannot enumerate accounts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub enum AuthenticateOutcome {
    /// A live session was opened.
    Ok,
    Bad,
    /// Too many recent failures; retry after `retry_after_ms`.
    Throttled,
    /// A second factor is owed; the session is open but `mfa_pending`.
    MfaRequired,
    /// A group requires MFA and none is enrolled; no session was opened.
    MfaEnrollmentRequired,
    /// The password must be changed first; no session was opened.
    CredentialChangeRequired,
}

/// The answer to `authenticate` / `external_login` / a second factor.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct AuthenticateResult {
    pub outcome: AuthenticateOutcome,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub principal_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub retry_after_ms: Option<u64>,
}

impl AuthenticateResult {
    /// The uniform `Bad` outcome: it names no principal, so a refused sign-in reveals nothing.
    pub fn bad() -> Self {
        Self {
            outcome: AuthenticateOutcome::Bad,
            principal_id: None,
            retry_after_ms: None,
        }
    }
}

/// The answer to `mfa enroll`: an `otpauth://` URI carrying the engine-generated secret.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct MfaProvisioning {
    pub provisioning_uri: String,
}

/// The pre-login state of one OIDC sign-in, released once by `consume_login_state`
/// (MEDULLA-IDENTITY-R750).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct LoginStateReleased {
    pub nonce: String,
    pub pkce_verifier: String,
}

/// A WebAuthn credential as the broker needs it to verify an assertion.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct WebauthnCredentialView {
    pub credential_id: String,
    pub public_key_cose: String,
    pub sign_count: u32,
    pub transports: Vec<String>,
    pub name: String,
}

/// Where a self-service reset link goes (`None`: nowhere, uniformly).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct ResetDelivery {
    pub email: Option<String>,
}

/// The closed answer of `session_liveness`. It carries no token, principal
/// or expiry: only the stored state of the named reference.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub enum SessionLiveness {
    Live,
    Revoked,
    Expired,
    /// The reference names an API key or an external identity, not a session.
    NotSessionBound,
}

/// Every identity op's answer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", content = "value", rename_all = "snake_case")]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub enum IdentityReply<C = ()> {
    ApprovalKey(super::approval_key::ApprovalKeyRecord),
    /// A write that answers nothing but whether it changed state.
    Done {
        changed: bool,
    },
    Config(IdentityConfig),
    Principal {
        principal_id: String,
    },
    /// `resolve_link`: the principal an external identity is linked to, `None` when it is not
    /// (MEDULLA-IDENTITY-R752).
    LinkedPrincipal {
        principal_id: Option<String>,
    },
    User(UserView),
    Users(Vec<UserView>),
    Holders(HolderPage),
    Resolution(PrincipalResolution<C>),
    Authenticate(AuthenticateResult),
    Sessions(Vec<SessionView>),
    /// Original durable session facts; never an admission credential.
    SessionRecord(super::projection::SessionRecordProjection),
    /// `session_liveness`: the stored state of one session reference.
    SessionLiveness(SessionLiveness),
    /// Facts from one GLOBAL identity/RBAC authority revision, not a per-session counter.
    SessionAuthority {
        record: super::projection::SessionRecordProjection,
        scopes: BTreeSet<String>,
        authority_revision: u64,
    },
    Roles(Vec<RoleRecord>),
    Groups(Vec<GroupRecord>),
    Idps(Vec<IdpConfig>),
    Audit(Vec<IdentityAuditEntry>),
    /// `export_sql`: the dump text.
    Sql(String),
    /// `list_provisioned`.
    Provisioned(Vec<ProvisionedUser>),
    DirectoryGroup(DirectoryGroup),
    DirectoryGroups(Vec<DirectoryGroup>),
    /// `webauthn_credentials`.
    WebauthnCredentials(Vec<WebauthnCredentialView>),
    /// `issue_password_reset`.
    ResetDelivery(ResetDelivery),
    /// `list_api_keys` (MEDULLA-IDENTITY-R730).
    ApiKeys(Vec<super::credentials::ApiKeyView>),
    /// `read_issuer_keys`, `rotate_issuer_key` (MEDULLA-IDENTITY-R732).
    IssuerKeys(Vec<super::credentials::IssuerKeyView>),
    /// `list_scim_clients` (MEDULLA-IDENTITY-R733).
    ScimClients(Vec<super::credentials::ScimClientView>),
    /// `create_scim_client`, `get_scim_client`, `update_scim_client` (MEDULLA-IDENTITY-R733).
    ScimClient(super::credentials::ScimClientView),
    /// `consume_mfa_challenge` (MEDULLA-IDENTITY-R735).
    MfaChallenge(super::credentials::MfaChallengeView),
    /// `mfa enroll`: the provisioning URI of the engine-held TOTP secret, answered once
    /// (MEDULLA-IDENTITY-R741). The store never builds it; the request boundary does, after the
    /// apply, from the sealed record.
    MfaProvisioning(MfaProvisioning),
    /// `consume_login_state` as the store answers it: the sealed payload. The request boundary
    /// unseals it after the apply and answers [`IdentityReply::LoginState`]; the plaintext is
    /// never stored or replicated (MEDULLA-IDENTITY-R750).
    LoginStateSealed {
        sealed: String,
    },
    /// `consume_login_state`: the nonce and PKCE verifier, answered once.
    LoginState(LoginStateReleased),
    /// `validate_policy`: the RBAC roles and grants a policy bundle lowers to
    /// (MEDULLA-IDENTITY-R702).
    PolicyCompiled {
        roles: Vec<crate::acl::Role>,
        grants: Vec<crate::acl::Grant>,
    },
    /// `grant_wire_login` (MEDULLA-ENGINE-PARITY-R007.4).
    WireLoginGranted(super::wire_login::WireLoginGranted),
    /// `revoke_wire_login` (MEDULLA-ENGINE-PARITY-R007.4).
    WireLoginRevoked(super::wire_login::WireLoginRevoked),
}

impl IdentityReply {
    /// Convert the raw store reply to the public authority-bearing reply.
    /// Only resolution replies invoke the fallible producer.
    pub fn try_with_request_context<C, E>(
        self,
        compose: impl FnOnce(PrincipalResolution) -> Result<PrincipalResolution<C>, E>,
    ) -> Result<IdentityReply<C>, E> {
        Ok(match self {
            Self::ApprovalKey(value) => IdentityReply::ApprovalKey(value),
            Self::Config(value) => IdentityReply::Config(value),
            Self::User(value) => IdentityReply::User(value),
            Self::Users(value) => IdentityReply::Users(value),
            Self::Holders(value) => IdentityReply::Holders(value),
            Self::Authenticate(value) => IdentityReply::Authenticate(value),
            Self::Sessions(value) => IdentityReply::Sessions(value),
            Self::SessionRecord(value) => IdentityReply::SessionRecord(value),
            Self::SessionLiveness(value) => IdentityReply::SessionLiveness(value),
            Self::SessionAuthority {
                record,
                scopes,
                authority_revision,
            } => IdentityReply::SessionAuthority {
                record,
                scopes,
                authority_revision,
            },
            Self::Roles(value) => IdentityReply::Roles(value),
            Self::Groups(value) => IdentityReply::Groups(value),
            Self::Idps(value) => IdentityReply::Idps(value),
            Self::Audit(value) => IdentityReply::Audit(value),
            Self::Sql(value) => IdentityReply::Sql(value),
            Self::Provisioned(value) => IdentityReply::Provisioned(value),
            Self::DirectoryGroup(value) => IdentityReply::DirectoryGroup(value),
            Self::DirectoryGroups(value) => IdentityReply::DirectoryGroups(value),
            Self::WebauthnCredentials(value) => IdentityReply::WebauthnCredentials(value),
            Self::ResetDelivery(value) => IdentityReply::ResetDelivery(value),
            Self::ApiKeys(value) => IdentityReply::ApiKeys(value),
            Self::IssuerKeys(value) => IdentityReply::IssuerKeys(value),
            Self::ScimClients(value) => IdentityReply::ScimClients(value),
            Self::ScimClient(value) => IdentityReply::ScimClient(value),
            Self::MfaChallenge(value) => IdentityReply::MfaChallenge(value),
            Self::MfaProvisioning(value) => IdentityReply::MfaProvisioning(value),
            Self::LoginStateSealed { sealed } => IdentityReply::LoginStateSealed { sealed },
            Self::LoginState(value) => IdentityReply::LoginState(value),
            Self::PolicyCompiled { roles, grants } => {
                IdentityReply::PolicyCompiled { roles, grants }
            }
            Self::WireLoginGranted(value) => IdentityReply::WireLoginGranted(value),
            Self::WireLoginRevoked(value) => IdentityReply::WireLoginRevoked(value),
            Self::Done { changed } => IdentityReply::Done { changed },
            Self::Principal { principal_id } => IdentityReply::Principal { principal_id },
            Self::LinkedPrincipal { principal_id } => {
                IdentityReply::LinkedPrincipal { principal_id }
            }
            Self::Resolution(value) => IdentityReply::Resolution(compose(value)?),
        })
    }
}
