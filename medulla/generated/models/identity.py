# Wire models for the engine methods, maintained by hand alongside the Rust
# serde types in crates/medulla-types (the source of truth).
"""Models: identity.

A new class goes beside the class that uses it. When classes of two modules use it,
it goes into a ``shared_*`` module. ``tests/test_models_package.py`` checks both.
"""

from __future__ import annotations

from enum import Enum
from typing import Annotated, Literal

from pydantic import AfterValidator, BaseModel, ConfigDict, Field

from .shared_base_1 import (
    Grant,
    GrantEffect,
    RbacAction,
    ResourceSelector,
    Role,
    _eg_unique_items,
)
from .shared_op import RequestContextClaims


class ApiKeyIssue(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    key_id: str
    principal_id: str
    scopes: Annotated[list[str], AfterValidator(_eg_unique_items)]
    secret: Secret
    session_token: Secret
    ttl_ms: Annotated[int, Field(ge=0)]


class AdminResetIssue(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    principal_id: str
    token: Secret
    ttl_ms: Annotated[int, Field(ge=0)]


class ApiKeyAdminIssue(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    key_id: str
    principal_id: str
    scopes: Annotated[list[str], AfterValidator(_eg_unique_items)]
    secret: Secret
    ttl_ms: Annotated[int, Field(ge=0)]


class ApiKeyView(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    created_at_ms: Annotated[int, Field(ge=0)]
    expires_at_ms: Annotated[int, Field(ge=0)]
    key_id: str
    last_used_at_ms: Annotated[int, Field(ge=0)] | None = None
    principal_id: str
    revoked_at_ms: Annotated[int, Field(ge=0)] | None = None
    scopes: Annotated[list[str], AfterValidator(_eg_unique_items)]


class MfaChallengeKind(str, Enum):
    ENROLLMENT = "enrollment"
    WEBAUTHN = "webauthn"


class MfaChallengeConsume(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    kind: MfaChallengeKind
    session_token: Secret


class MfaChallengeIssue(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    challenge: str
    kind: MfaChallengeKind
    session_token: Secret


class MfaChallengeView(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    challenge: str
    expires_at_ms: Annotated[int, Field(ge=0)]
    kind: MfaChallengeKind


class MfaCodeRequest(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    code: Secret | None = None
    session: Secret
    tenant: str


class MfaEnrollRequest(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    hash_variant: str | None = None
    session: Secret
    tenant: str


class MfaProvisioning(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    provisioning_uri: str


class IssuerKeyRotate(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    algorithm: str
    kid: str
    public_key_hex: str


class IssuerKeyView(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    algorithm: str
    created_at_ms: Annotated[int, Field(ge=0)]
    kid: str
    public_key_hex: str
    retired_at_ms: Annotated[int, Field(ge=0)] | None = None
    state: str


class ScimClientCreate(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    client_id: str
    label: str
    secret: Secret
    ttl_ms: Annotated[int, Field(ge=0)]


class ScimClientUpdate(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    client_id: str
    label: str | None = None
    secret: Secret | None = None
    ttl_ms: Annotated[int, Field(ge=0)] | None = None


class ScimClientUse(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    client_id: str
    secret: Secret


class ScimClientView(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    client_id: str
    created_at_ms: Annotated[int, Field(ge=0)]
    expires_at_ms: Annotated[int, Field(ge=0)]
    label: str


class SessionHandleRef(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    handle: str


class ApiKeyUse(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    key_id: str
    secret: Secret


class ApprovalKeyAttestation(str, Enum):
    BROKER_VERIFIED_ED25519 = "broker_verified_ed25519"


class ApprovalKeyBinding(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    expected_revision: Annotated[int, Field(ge=0)]
    expires_at_ms: Annotated[int, Field(ge=0)]
    key_id: str
    principal_id: str
    public_key_hex: str
    purpose: ApprovalKeyPurpose
    tenant: str


class ApprovalKeyLookup(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    key_id: str
    principal_id: str
    purpose: ApprovalKeyPurpose


class ApprovalKeyPurpose(str, Enum):
    SIGNED_APPROVAL = "signed_approval"


class ApprovalKeyRecord(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    expires_at_ms: Annotated[int, Field(ge=0)]
    key_id: str
    principal_id: str
    public_key_hex: str
    purpose: ApprovalKeyPurpose
    revision: Annotated[int, Field(ge=0)]
    revoked_at_ms: Annotated[int, Field(ge=0)] | None = None
    tenant: str


class ApprovalKeyRegistration(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    attestation: ApprovalKeyAttestation
    binding: ApprovalKeyBinding
    session_token: Secret


class ApprovalKeyRevocation(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    expected_revision: Annotated[int, Field(ge=0)]
    key: ApprovalKeyLookup
    session_token: Secret


class AuthMode(str, Enum):
    NONE = "none"
    LOCAL = "local"
    EXTERNAL = "external"


class AuthenticateOutcome(str, Enum):
    BAD = "bad"
    OK = "ok"
    THROTTLED = "throttled"
    MFA_REQUIRED = "mfa_required"
    MFA_ENROLLMENT_REQUIRED = "mfa_enrollment_required"
    CREDENTIAL_CHANGE_REQUIRED = "credential_change_required"


class AuthenticateRequest(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    ip_prefix: str | None = None
    new_password: Secret | None = None
    password: Secret
    session_token: Secret
    username: str


class AuthenticateResult(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    outcome: AuthenticateOutcome
    principal_id: str | None = None
    retry_after_ms: Annotated[int, Field(ge=0)] | None = None


class BindingChange(str, Enum):
    ADD = "add"
    REMOVE = "remove"


class CreateUserRequest(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    display_name: str | None = None
    email: str | None = None
    groups: CreateUserRequestGroups = Field(default_factory=list)
    kind: UserKind
    must_change: bool | None = None
    password: Secret | None = None
    principal_id: str | None = None
    roles: CreateUserRequestRoles = Field(default_factory=list)
    username: str


class DirectoryGroup(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    display_name: str
    external_id: str | None = None
    group_id: str
    idp_id: str
    members: DirectoryGroupMembers = Field(default_factory=list)


class DirectoryGroupQuery(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    after: str | None = None
    display_name: str | None = None
    external_id: str | None = None
    group_id: str | None = None
    idp_id: str
    limit: Annotated[int, Field(ge=0)]


class DirectoryGroupRef(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    group_id: str
    idp_id: str


class ExternalLogin(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    claims: dict[str, list[str]] | None = None
    idp_id: str
    ip_prefix: str | None = None
    session_token: Secret
    subject: str
    username_hint: str | None = None


class GroupMembershipChange(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    change: BindingChange
    group_id: str
    principal_id: str


class GroupRecord(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    builtin: bool | None = None
    group_id: str
    members: dict[str, str] | None = None
    mfa_required: bool | None = None
    name: str
    roles: GroupRecordRoles = Field(default_factory=list)
    source: str


class GroupUpsert(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    group_id: str
    mfa_required: bool | None = None
    name: str
    roles: GroupUpsertRoles = Field(default_factory=list)


class IdentityActor(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    delegated: bool
    principal_id: str
    scopes: Annotated[list[str], AfterValidator(_eg_unique_items)]


class IdentityAuditEntry(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    actor: str
    at_ms: Annotated[int, Field(ge=0)]
    chain: str
    detail: str | None = None
    event: IdentityEvent
    ip_prefix: str | None = None
    prev: str
    seq: Annotated[int, Field(ge=0)]
    target: str | None = None
    tenant: str | None = None
    authorization_digest: AuthorizationDigestChange | None = None


class IdentityConfig(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    absolute_ms: Annotated[int, Field(ge=0)]
    epoch: Annotated[int, Field(ge=0)]
    idle_ms: Annotated[int, Field(ge=0)]
    initialized_at_ms: Annotated[int, Field(ge=0)]
    issuer_kid_current: str | None = None
    local_fallback: LocalFallback
    mode: AuthMode
    password_min_chars: Annotated[int, Field(ge=0)]
    privileged_absolute_ms: Annotated[int, Field(ge=0)]
    privileged_idle_ms: Annotated[int, Field(ge=0)]
    registration_policy: RegistrationPolicy


class IdentityOpConfigInitialize(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    family: Literal["config"]
    op: Literal["initialize"]
    request: InitializeRequest


class IdentityOpConfigTransition(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    family: Literal["config"]
    op: Literal["transition"]
    request: ModeTransition


class IdentityOpConfigUpdatePolicy(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    family: Literal["config"]
    op: Literal["update_policy"]
    request: PolicyUpdate


class IdentityOpConfigGet(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    family: Literal["config"]
    op: Literal["get"]


class IdentityOpConfigAudit(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    family: Literal["config"]
    op: Literal["audit"]
    request: ListQuery


class IdentityOpConfigExportSql(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    family: Literal["config"]
    op: Literal["export_sql"]


class IdentityOpConfigImportSql(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    family: Literal["config"]
    op: Literal["import_sql"]
    request: SqlDump


class IdentityOpConfigRepairSystemIdentity(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    family: Literal["config"]
    op: Literal["repair_system_identity"]
    request: ObjectRef


IdentityOpConfig = Annotated[
    IdentityOpConfigInitialize
    | IdentityOpConfigTransition
    | IdentityOpConfigUpdatePolicy
    | IdentityOpConfigGet
    | IdentityOpConfigAudit
    | IdentityOpConfigExportSql
    | IdentityOpConfigImportSql
    | IdentityOpConfigRepairSystemIdentity,
    Field(discriminator="op"),
]


class IdentityOpUserCreate(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    family: Literal["user"]
    op: Literal["create"]
    request: CreateUserRequest


class IdentityOpUserUpdate(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    family: Literal["user"]
    op: Literal["update"]
    request: UserUpdate


class IdentityOpUserSetStatus(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    family: Literal["user"]
    op: Literal["set_status"]
    request: UserStatusChange


class IdentityOpUserUnlock(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    family: Literal["user"]
    op: Literal["unlock"]
    request: ObjectRef


class IdentityOpUserGet(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    family: Literal["user"]
    op: Literal["get"]
    request: ObjectRef


class IdentityOpUserList(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    family: Literal["user"]
    op: Literal["list"]
    request: ListQuery


class IdentityOpUserResolve(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    family: Literal["user"]
    op: Literal["resolve"]
    request: ObjectRef


IdentityOpUser = Annotated[
    IdentityOpUserCreate
    | IdentityOpUserUpdate
    | IdentityOpUserSetStatus
    | IdentityOpUserUnlock
    | IdentityOpUserGet
    | IdentityOpUserList
    | IdentityOpUserResolve,
    Field(discriminator="op"),
]


class IdentityOpCredentialRegisterApprovalKey(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    family: Literal["credential"]
    op: Literal["register_approval_key"]
    request: ApprovalKeyRegistration


class IdentityOpCredentialInspectApprovalKey(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    family: Literal["credential"]
    op: Literal["inspect_approval_key"]
    request: ApprovalKeyLookup


class IdentityOpCredentialRevokeApprovalKey(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    family: Literal["credential"]
    op: Literal["revoke_approval_key"]
    request: ApprovalKeyRevocation


class IdentityOpCredentialSetPassword(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    family: Literal["credential"]
    op: Literal["set_password"]
    request: PasswordSet


class IdentityOpCredentialChangePassword(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    family: Literal["credential"]
    op: Literal["change_password"]
    request: PasswordChange


class IdentityOpCredentialAuthenticate(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    family: Literal["credential"]
    op: Literal["authenticate"]
    request: AuthenticateRequest


class IdentityOpCredentialExternalLogin(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    family: Literal["credential"]
    op: Literal["external_login"]
    request: ExternalLogin


class IdentityOpCredentialBootstrapSession(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    family: Literal["credential"]
    op: Literal["bootstrap_session"]
    request: SessionTouch


IdentityOpCredential = Annotated[
    IdentityOpCredentialRegisterApprovalKey
    | IdentityOpCredentialInspectApprovalKey
    | IdentityOpCredentialRevokeApprovalKey
    | IdentityOpCredentialSetPassword
    | IdentityOpCredentialChangePassword
    | IdentityOpCredentialAuthenticate
    | IdentityOpCredentialExternalLogin
    | IdentityOpCredentialBootstrapSession,
    Field(discriminator="op"),
]


class IdentityOpSessionInspectReference(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    family: Literal["session"]
    op: Literal["inspect_reference"]
    session_ref: str
    tenant: str


class IdentityOpSessionRenewReference(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    expected_authority_revision: Annotated[int, Field(ge=0)]
    expected_scopes: Annotated[list[str], AfterValidator(_eg_unique_items)]
    family: Literal["session"]
    op: Literal["renew_reference"]
    session_ref: str
    tenant: str


class IdentityOpSessionResolve(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    family: Literal["session"]
    op: Literal["resolve"]
    request: SessionTouch


class IdentityOpSessionRevoke(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    family: Literal["session"]
    op: Literal["revoke"]
    request: SessionTouch


class IdentityOpSessionRevokeAll(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    family: Literal["session"]
    op: Literal["revoke_all"]
    request: ObjectRef


class IdentityOpSessionList(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    family: Literal["session"]
    op: Literal["list"]
    request: ObjectRef


class IdentityOpSessionLiveness(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    family: Literal["session"]
    op: Literal["liveness"]
    session_ref: str
    tenant: str


class IdentityOpSessionRevokeByHandle(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    family: Literal["session"]
    op: Literal["revoke_by_handle"]
    request: SessionHandleRef


IdentityOpSession = Annotated[
    IdentityOpSessionInspectReference
    | IdentityOpSessionRenewReference
    | IdentityOpSessionResolve
    | IdentityOpSessionRevoke
    | IdentityOpSessionRevokeAll
    | IdentityOpSessionList
    | IdentityOpSessionLiveness
    | IdentityOpSessionRevokeByHandle,
    Field(discriminator="op"),
]


class IdentityOpTokenIssueOneTime(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    family: Literal["token"]
    op: Literal["issue_one_time"]
    request: OneTimeTokenIssue


class IdentityOpTokenRedeemOneTime(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    family: Literal["token"]
    op: Literal["redeem_one_time"]
    request: TokenRedeem


class IdentityOpTokenIssueApiKey(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    family: Literal["token"]
    op: Literal["issue_api_key"]
    request: ApiKeyIssue


class IdentityOpTokenVerifyApiKey(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    family: Literal["token"]
    op: Literal["verify_api_key"]
    request: ApiKeyUse


class IdentityOpTokenRevokeApiKey(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    family: Literal["token"]
    op: Literal["revoke_api_key"]
    request: ObjectRef


class IdentityOpTokenIssuePasswordReset(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    family: Literal["token"]
    op: Literal["issue_password_reset"]
    request: PasswordResetIssue


class IdentityOpTokenListApiKeys(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    family: Literal["token"]
    op: Literal["list_api_keys"]
    request: ObjectRef


class IdentityOpTokenIssueApiKeyAdmin(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    family: Literal["token"]
    op: Literal["issue_api_key_admin"]
    request: ApiKeyAdminIssue


class IdentityOpTokenReadIssuerKeys(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    family: Literal["token"]
    op: Literal["read_issuer_keys"]


class IdentityOpTokenRotateIssuerKey(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    family: Literal["token"]
    op: Literal["rotate_issuer_key"]
    request: IssuerKeyRotate


class IdentityOpTokenCreateScimClient(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    family: Literal["token"]
    op: Literal["create_scim_client"]
    request: ScimClientCreate


class IdentityOpTokenListScimClients(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    family: Literal["token"]
    op: Literal["list_scim_clients"]


class IdentityOpTokenGetScimClient(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    family: Literal["token"]
    op: Literal["get_scim_client"]
    request: ObjectRef


class IdentityOpTokenUpdateScimClient(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    family: Literal["token"]
    op: Literal["update_scim_client"]
    request: ScimClientUpdate


class IdentityOpTokenDeleteScimClient(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    family: Literal["token"]
    op: Literal["delete_scim_client"]
    request: ObjectRef


class IdentityOpTokenVerifyScimClient(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    family: Literal["token"]
    op: Literal["verify_scim_client"]
    request: ScimClientUse


class IdentityOpTokenIssueAdminReset(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    family: Literal["token"]
    op: Literal["issue_admin_reset"]
    request: AdminResetIssue


class IdentityOpTokenRegisterLoginState(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    family: Literal["token"]
    op: Literal["register_login_state"]
    request: LoginStateRegister


class IdentityOpTokenConsumeLoginState(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    family: Literal["token"]
    op: Literal["consume_login_state"]
    request: LoginStateConsume


class IdentityOpTokenRegisterAssertion(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    family: Literal["token"]
    op: Literal["register_assertion"]
    request: AssertionRegister


IdentityOpToken = Annotated[
    IdentityOpTokenIssueOneTime
    | IdentityOpTokenRedeemOneTime
    | IdentityOpTokenIssueApiKey
    | IdentityOpTokenVerifyApiKey
    | IdentityOpTokenRevokeApiKey
    | IdentityOpTokenIssuePasswordReset
    | IdentityOpTokenListApiKeys
    | IdentityOpTokenIssueApiKeyAdmin
    | IdentityOpTokenReadIssuerKeys
    | IdentityOpTokenRotateIssuerKey
    | IdentityOpTokenCreateScimClient
    | IdentityOpTokenListScimClients
    | IdentityOpTokenGetScimClient
    | IdentityOpTokenUpdateScimClient
    | IdentityOpTokenDeleteScimClient
    | IdentityOpTokenVerifyScimClient
    | IdentityOpTokenIssueAdminReset
    | IdentityOpTokenRegisterLoginState
    | IdentityOpTokenConsumeLoginState
    | IdentityOpTokenRegisterAssertion,
    Field(discriminator="op"),
]


class IdentityOpMfaEnroll(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    family: Literal["mfa"]
    op: Literal["enroll"]
    request: MfaEnrollRequest


class IdentityOpMfaConfirm(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    family: Literal["mfa"]
    op: Literal["confirm"]
    request: MfaCodeRequest


class IdentityOpMfaVerify(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    family: Literal["mfa"]
    op: Literal["verify"]
    request: MfaCodeRequest


class IdentityOpMfaDisable(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    family: Literal["mfa"]
    op: Literal["disable"]
    request: MfaCodeRequest


class IdentityOpMfaSetRecoveryCodes(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    family: Literal["mfa"]
    op: Literal["set_recovery_codes"]
    request: RecoveryCodesSet


class IdentityOpMfaConsumeRecoveryCode(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    family: Literal["mfa"]
    op: Literal["consume_recovery_code"]
    request: SessionTouch


class IdentityOpMfaRegisterWebauthn(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    family: Literal["mfa"]
    op: Literal["register_webauthn"]
    request: WebauthnCredential


class IdentityOpMfaWebauthnCredentials(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    family: Literal["mfa"]
    op: Literal["webauthn_credentials"]
    request: SessionTouch


class IdentityOpMfaVerifyWebauthn(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    family: Literal["mfa"]
    op: Literal["verify_webauthn"]
    request: WebauthnUse


class IdentityOpMfaRemoveWebauthn(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    family: Literal["mfa"]
    op: Literal["remove_webauthn"]
    request: ObjectRef


class IdentityOpMfaIssueChallenge(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    family: Literal["mfa"]
    op: Literal["issue_challenge"]
    request: MfaChallengeIssue


class IdentityOpMfaConsumeChallenge(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    family: Literal["mfa"]
    op: Literal["consume_challenge"]
    request: MfaChallengeConsume


IdentityOpMfa = Annotated[
    IdentityOpMfaEnroll
    | IdentityOpMfaConfirm
    | IdentityOpMfaVerify
    | IdentityOpMfaDisable
    | IdentityOpMfaSetRecoveryCodes
    | IdentityOpMfaConsumeRecoveryCode
    | IdentityOpMfaRegisterWebauthn
    | IdentityOpMfaWebauthnCredentials
    | IdentityOpMfaVerifyWebauthn
    | IdentityOpMfaRemoveWebauthn
    | IdentityOpMfaIssueChallenge
    | IdentityOpMfaConsumeChallenge,
    Field(discriminator="op"),
]


class IdentityOpAccessUpsertRole(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    family: Literal["access"]
    op: Literal["upsert_role"]
    request: RoleUpsert


class IdentityOpAccessRemoveRole(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    family: Literal["access"]
    op: Literal["remove_role"]
    request: ObjectRef


class IdentityOpAccessUpsertGroup(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    family: Literal["access"]
    op: Literal["upsert_group"]
    request: GroupUpsert


class IdentityOpAccessRemoveGroup(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    family: Literal["access"]
    op: Literal["remove_group"]
    request: ObjectRef


class IdentityOpAccessChangeMembership(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    family: Literal["access"]
    op: Literal["change_membership"]
    request: GroupMembershipChange


class IdentityOpAccessChangeUserRole(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    family: Literal["access"]
    op: Literal["change_user_role"]
    request: UserRoleChange


class IdentityOpAccessListRoles(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    family: Literal["access"]
    op: Literal["list_roles"]


class IdentityOpAccessListGroups(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    family: Literal["access"]
    op: Literal["list_groups"]


IdentityOpAccess = Annotated[
    IdentityOpAccessUpsertRole
    | IdentityOpAccessRemoveRole
    | IdentityOpAccessUpsertGroup
    | IdentityOpAccessRemoveGroup
    | IdentityOpAccessChangeMembership
    | IdentityOpAccessChangeUserRole
    | IdentityOpAccessListRoles
    | IdentityOpAccessListGroups,
    Field(discriminator="op"),
]


class IdentityOpIdpUpsert(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    family: Literal["idp"]
    op: Literal["upsert"]
    request: IdpConfig


class IdentityOpIdpRemove(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    family: Literal["idp"]
    op: Literal["remove"]
    request: ObjectRef


class IdentityOpIdpLink(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    family: Literal["idp"]
    op: Literal["link"]
    request: LinkRequest


class IdentityOpIdpUnlink(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    family: Literal["idp"]
    op: Literal["unlink"]
    request: LinkRequest


class IdentityOpIdpResolveLink(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    family: Literal["idp"]
    op: Literal["resolve_link"]
    request: LinkRequest


class IdentityOpIdpList(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    family: Literal["idp"]
    op: Literal["list"]


class IdentityOpIdpProvision(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    family: Literal["idp"]
    op: Literal["provision"]
    request: ProvisionSubject


class IdentityOpIdpListProvisioned(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    family: Literal["idp"]
    op: Literal["list_provisioned"]
    request: ProvisionedQuery


class IdentityOpIdpProvisionGroup(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    family: Literal["idp"]
    op: Literal["provision_group"]
    request: DirectoryGroup


class IdentityOpIdpRemoveDirectoryGroup(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    family: Literal["idp"]
    op: Literal["remove_directory_group"]
    request: DirectoryGroupRef


class IdentityOpIdpListDirectoryGroups(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    family: Literal["idp"]
    op: Literal["list_directory_groups"]
    request: DirectoryGroupQuery


IdentityOpIdp = Annotated[
    IdentityOpIdpUpsert
    | IdentityOpIdpRemove
    | IdentityOpIdpLink
    | IdentityOpIdpUnlink
    | IdentityOpIdpResolveLink
    | IdentityOpIdpList
    | IdentityOpIdpProvision
    | IdentityOpIdpListProvisioned
    | IdentityOpIdpProvisionGroup
    | IdentityOpIdpRemoveDirectoryGroup
    | IdentityOpIdpListDirectoryGroups,
    Field(discriminator="op"),
]


class IdentityOpWireLoginGrant(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    family: Literal["wire_login"]
    op: Literal["grant"]
    request: WireLoginGrant


class IdentityOpWireLoginRevoke(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    family: Literal["wire_login"]
    op: Literal["revoke"]
    request: WireLoginRevoke


IdentityOpWireLogin = Annotated[
    IdentityOpWireLoginGrant | IdentityOpWireLoginRevoke,
    Field(discriminator="op"),
]


class IdentityOpDelegationRecord(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    family: Literal["delegation"]
    op: Literal["record"]
    request: DelegationRecordWrite


class IdentityOpDelegationRevoke(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    family: Literal["delegation"]
    op: Literal["revoke"]
    request: ObjectRef


IdentityOpDelegation = Annotated[
    IdentityOpDelegationRecord | IdentityOpDelegationRevoke,
    Field(discriminator="op"),
]


class IdentityOpPolicyValidate(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    family: Literal["policy"]
    op: Literal["validate"]
    bundle: PolicyRuleBundle


class IdentityOpPolicyBind(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    family: Literal["policy"]
    op: Literal["bind"]
    bundle: PolicyRuleBundle


class IdentityOpPolicyUnbind(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    family: Literal["policy"]
    op: Literal["unbind"]
    scope: PolicyBundleScope


IdentityOpPolicy = Annotated[
    IdentityOpPolicyValidate | IdentityOpPolicyBind | IdentityOpPolicyUnbind,
    Field(discriminator="op"),
]


IdentityOp = Annotated[
    IdentityOpConfig
    | IdentityOpUser
    | IdentityOpCredential
    | IdentityOpSession
    | IdentityOpToken
    | IdentityOpMfa
    | IdentityOpAccess
    | IdentityOpIdp
    | IdentityOpWireLogin
    | IdentityOpDelegation
    | IdentityOpPolicy,
    Field(discriminator="family"),
]


class IdentityReplyApprovalKey(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    kind: Literal["approval_key"]
    value: ApprovalKeyRecord


class IdentityReplyDone(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    kind: Literal["done"]
    value: IdentityReplyDoneValue


class IdentityReplyConfig(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    kind: Literal["config"]
    value: IdentityConfig


class IdentityReplyPrincipal(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    kind: Literal["principal"]
    value: IdentityReplyPrincipalValue


class IdentityReplyLinkedPrincipal(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    kind: Literal["linked_principal"]
    value: IdentityReplyLinkedPrincipalValue


class IdentityReplyUser(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    kind: Literal["user"]
    value: UserView


class IdentityReplyUsers(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    kind: Literal["users"]
    value: list[UserView]


class IdentityReplyResolution(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    kind: Literal["resolution"]
    value: PrincipalResolution


class IdentityReplyAuthenticate(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    kind: Literal["authenticate"]
    value: AuthenticateResult


class IdentityReplySessions(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    kind: Literal["sessions"]
    value: list[SessionView]


class IdentityReplySessionRecord(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    kind: Literal["session_record"]
    value: SessionRecordProjection


class SessionLiveness(str, Enum):
    LIVE = "live"
    REVOKED = "revoked"
    EXPIRED = "expired"
    NOT_SESSION_BOUND = "not_session_bound"


class IdentityReplySessionLiveness(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    kind: Literal["session_liveness"]
    value: SessionLiveness


class IdentityReplySessionAuthority(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    kind: Literal["session_authority"]
    value: IdentityReplySessionAuthorityValue


class IdentityReplyRoles(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    kind: Literal["roles"]
    value: list[RoleRecord]


class IdentityReplyGroups(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    kind: Literal["groups"]
    value: list[GroupRecord]


class IdentityReplyIdps(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    kind: Literal["idps"]
    value: list[IdpConfig]


class IdentityReplyAudit(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    kind: Literal["audit"]
    value: list[IdentityAuditEntry]


class IdentityReplySql(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    kind: Literal["sql"]
    value: str


class IdentityReplyProvisioned(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    kind: Literal["provisioned"]
    value: list[ProvisionedUser]


class IdentityReplyDirectoryGroup(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    kind: Literal["directory_group"]
    value: DirectoryGroup


class IdentityReplyDirectoryGroups(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    kind: Literal["directory_groups"]
    value: list[DirectoryGroup]


class IdentityReplyWebauthnCredentials(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    kind: Literal["webauthn_credentials"]
    value: list[WebauthnCredentialView]


class IdentityReplyResetDelivery(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    kind: Literal["reset_delivery"]
    value: ResetDelivery


class IdentityReplyApiKeys(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    kind: Literal["api_keys"]
    value: list[ApiKeyView]


class IdentityReplyIssuerKeys(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    kind: Literal["issuer_keys"]
    value: list[IssuerKeyView]


class IdentityReplyScimClients(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    kind: Literal["scim_clients"]
    value: list[ScimClientView]


class IdentityReplyScimClient(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    kind: Literal["scim_client"]
    value: ScimClientView


class IdentityReplyMfaChallenge(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    kind: Literal["mfa_challenge"]
    value: MfaChallengeView


class IdentityReplyMfaProvisioning(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    kind: Literal["mfa_provisioning"]
    value: MfaProvisioning


class IdentityReplyPolicyCompiled(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    kind: Literal["policy_compiled"]
    value: IdentityReplyPolicyCompiledValue


class IdentityReplyWireLoginGranted(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    kind: Literal["wire_login_granted"]
    value: WireLoginGranted


class IdentityReplyWireLoginRevoked(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    kind: Literal["wire_login_revoked"]
    value: WireLoginRevoked


class IdentityReplyLoginStateSealed(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    kind: Literal["login_state_sealed"]
    value: LoginStateSealedValue


class IdentityReplyLoginState(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    kind: Literal["login_state"]
    value: LoginStateReleased


IdentityReply = Annotated[
    IdentityReplyApprovalKey
    | IdentityReplyDone
    | IdentityReplyConfig
    | IdentityReplyPrincipal
    | IdentityReplyLinkedPrincipal
    | IdentityReplyUser
    | IdentityReplyUsers
    | IdentityReplyResolution
    | IdentityReplyAuthenticate
    | IdentityReplySessions
    | IdentityReplySessionRecord
    | IdentityReplySessionLiveness
    | IdentityReplySessionAuthority
    | IdentityReplyRoles
    | IdentityReplyGroups
    | IdentityReplyIdps
    | IdentityReplyAudit
    | IdentityReplySql
    | IdentityReplyProvisioned
    | IdentityReplyDirectoryGroup
    | IdentityReplyDirectoryGroups
    | IdentityReplyWebauthnCredentials
    | IdentityReplyResetDelivery
    | IdentityReplyPolicyCompiled
    | IdentityReplyWireLoginGranted
    | IdentityReplyWireLoginRevoked
    | IdentityReplyApiKeys
    | IdentityReplyIssuerKeys
    | IdentityReplyScimClients
    | IdentityReplyScimClient
    | IdentityReplyMfaChallenge
    | IdentityReplyMfaProvisioning
    | IdentityReplyLoginStateSealed
    | IdentityReplyLoginState,
    Field(discriminator="kind"),
]


class IdentityReplyDoneValue(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    changed: bool


class IdentityReplyLinkedPrincipalValue(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    principal_id: str | None = None


class IdentityReplyPolicyCompiledValue(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    grants: list[Grant]
    roles: list[Role]


class IdentityReplyPrincipalValue(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    principal_id: str


class IdentityReplySessionAuthorityValue(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    authority_revision: Annotated[int, Field(ge=0)]
    record: SessionRecordProjection
    scopes: Annotated[list[str], AfterValidator(_eg_unique_items)]


class IdentityStamp(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    actor: IdentityActor
    engine_loopback: bool | None = None
    minted_principal_id: str | None = None
    minted_session_ref: str | None = None
    password_check: PasswordCheck | None = None
    password_hash: str | None = None
    sealed_secret: str | None = None
    session_tenant: str | None = None
    token_hashes: list[str] = Field(default_factory=list)
    totp_step: Annotated[int, Field(ge=0)] | None = None


class IdpConfig(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    config_json: str
    display_name: str
    email_domains: list[str] = Field(default_factory=list)
    enabled: bool
    idp_id: str
    jit_policy: JitPolicy
    kind: IdpKind
    order: Annotated[int, Field(ge=0)] | None = None
    rules: list[MappingRule] = Field(default_factory=list)
    secret_ref: str | None = None


class IdpKind(str, Enum):
    OIDC = "oidc"
    SAML = "saml"
    LDAP = "ldap"
    SCIM = "scim"


class InitializeRequest(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    admin_password: Secret | None = None
    admin_username: str | None = None
    mode: AuthMode


class JitPolicy(str, Enum):
    DENY = "deny"
    CREATE = "create"
    LINK_BY_VERIFIED_EMAIL = "link_by_verified_email"


class LinkRequest(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    idp_id: str
    principal_id: str | None = None
    subject: str


class ListQuery(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    after: str | None = None
    limit: Annotated[int, Field(ge=0)]


class MappingRule(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    claim_path: str
    match_kind: str
    privileged: bool | None = None
    rule_id: str
    target: str
    value: str


class MethodIdentity(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["Identity"]
    params: MethodIdentityParams


class MethodIdentityParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    op: IdentityOp
    stamp: IdentityStamp | None = None


class ModeTransition(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    expected_epoch: Annotated[int, Field(ge=0)]
    issuer_kid: str
    local_fallback: LocalFallback | None = None
    to: AuthMode


class ObjectRef(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    id: str


class LoginStateRegister(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    nonce: Secret
    pkce_verifier: Secret
    state: Secret
    ttl_ms: Annotated[int, Field(ge=0)]


class LoginStateConsume(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    state: Secret


class LoginStateReleased(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    nonce: str
    pkce_verifier: str


class LoginStateSealedValue(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    sealed: str


class AssertionRegister(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    assertion_id: str
    idp_id: str
    not_on_or_after_ms: Annotated[int, Field(ge=0)]


class OneTimeTokenIssue(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    principal_id: str | None = None
    purpose: TokenPurpose
    session_token: Secret
    token: Secret
    ttl_ms: Annotated[int, Field(ge=0)]


class PasswordChange(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    current: Secret
    new: Secret


class PasswordCheck(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    generation: Annotated[int, Field(ge=0)] | None = None
    matched: bool
    principal_id: str | None = None
    rehash: str | None = None


class PasswordResetIssue(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    token: Secret
    ttl_ms: Annotated[int, Field(ge=0)]
    username: str


class PasswordSet(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    must_change: bool | None = None
    password: Secret
    principal_id: str


class PolicyUpdate(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    expected_epoch: Annotated[int, Field(ge=0)]
    local_fallback: LocalFallback | None = None
    password_min_chars: Annotated[int, Field(ge=0)] | None = None
    registration_policy: RegistrationPolicy | None = None


class UserStatus(str, Enum):
    ACTIVE = "active"
    DISABLED = "disabled"
    PENDING_RESET = "pending_reset"
    PENDING_VERIFICATION = "pending_verification"
    DEPROVISIONED = "deprovisioned"


class PrincipalResolution(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    groups: Annotated[list[str], AfterValidator(_eg_unique_items)]
    is_bootstrap: bool
    kind: UserKind
    mfa_enrolled: bool
    mfa_required: bool
    principal_id: str
    request_context: RequestContextClaims
    roles: Annotated[list[str], AfterValidator(_eg_unique_items)]
    scopes: Annotated[list[str], AfterValidator(_eg_unique_items)]
    session_mfa_pending: bool | None = None
    session_record: SessionRecordProjection | None = None
    status: UserStatus
    username: str


class ProvisionSubject(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    active: bool
    claims: dict[str, list[str]] | None = None
    display_name: str | None = None
    email: str | None = None
    idp_id: str
    subject: str
    username: str


class ProvisionedQuery(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    after: str | None = None
    idp_id: str
    limit: Annotated[int, Field(ge=0)]
    principal_id: str | None = None
    subject: str | None = None
    username: str | None = None


class ProvisionedUser(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    subject: str
    user: UserView


class RecoveryCodesSet(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    codes: list[Secret]
    session_token: Secret


class ResetDelivery(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    email: str | None = None


class RoleGraphGrant(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    action: RbacAction
    effect: GrantEffect
    resource: ResourceSelector


class RoleRecord(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    builtin: bool | None = None
    description: str | None = None
    graph_grants: list[RoleGraphGrant] = Field(default_factory=list)
    name: str
    role_id: str
    scopes: RoleRecordScopes = Field(default_factory=list)


class RoleUpsert(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    description: str | None = None
    graph_grants: list[RoleGraphGrant] = Field(default_factory=list)
    name: str
    role_id: str
    scopes: RoleUpsertScopes = Field(default_factory=list)


class SessionRecordProjection(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    absolute_expires_at_ms: Annotated[int, Field(ge=0)]
    idle_expires_at_ms: Annotated[int, Field(ge=0)]
    mfa_at_ms: Annotated[int, Field(ge=0)] | None
    principal_id: str
    session_ref: str
    tenant: str


class SessionTouch(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    code: Secret | None = None
    refresh: bool | None = None
    session_token: Secret


class SessionView(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    absolute_expires_at_ms: Annotated[int, Field(ge=0)]
    auth_methods: list[str]
    created_at_ms: Annotated[int, Field(ge=0)]
    handle: str
    idle_expires_at_ms: Annotated[int, Field(ge=0)]
    ip_prefix: str | None = None
    last_seen_at_ms: Annotated[int, Field(ge=0)]
    mfa_pending: bool
    principal_id: str
    revoked: bool


class SqlDump(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    sql: str


class TokenPurpose(str, Enum):
    CREDENTIAL_RESET = "credential_reset"
    EMAIL_VERIFY = "email_verify"
    INVITE = "invite"
    LINK_CLAIM = "link_claim"
    ADMIN_RESET = "admin_reset"
    LOGIN_STATE = "login_state"


class TokenRedeem(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    link: LinkRequest | None = None
    new_password: Secret | None = None
    purpose: TokenPurpose
    token: Secret


class UserKind(str, Enum):
    HUMAN = "human"
    SERVICE = "service"


class UserRoleChange(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    change: BindingChange
    principal_id: str
    role_id: str


class UserStatusChange(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    principal_id: str
    status: UserStatus


class UserUpdate(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    display_name: str | None = None
    email: str | None = None
    principal_id: str
    username: str | None = None


class UserView(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    created_at_ms: Annotated[int, Field(ge=0)]
    display_name: str | None = None
    email: str | None = None
    has_password: bool
    is_bootstrap: bool
    kind: UserKind
    last_login_at_ms: Annotated[int, Field(ge=0)] | None = None
    principal_id: str
    recovery_codes_left: Annotated[int, Field(ge=0)]
    roles: Annotated[list[str], AfterValidator(_eg_unique_items)]
    source: str
    status: UserStatus
    totp_enrolled: bool
    username: str


class WebauthnCredential(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    aaguid: str | None = None
    credential_id: str
    name: str
    public_key_cose: str
    session_token: Secret
    sign_count: Annotated[int, Field(ge=0)]
    transports: list[str] = Field(default_factory=list)


class WebauthnCredentialView(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    credential_id: str
    name: str
    public_key_cose: str
    sign_count: Annotated[int, Field(ge=0)]
    transports: list[str]


class WebauthnUse(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    credential_id: str
    new_sign_count: Annotated[int, Field(ge=0)]
    session_token: Secret


class WireLoginGrant(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    kind: WireLoginKind
    login: str
    principal: str
    scopes: list[str] = Field(default_factory=lambda: ["kg:read", "kg:write"])
    verifier: str


class WireLoginGranted(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    created_ms: Annotated[int, Field(ge=0)]
    kind: WireLoginKind
    login: str
    principal: str
    scopes: list[str]
    tenant: str


class WireLoginKind(str, Enum):
    PASSWORD = "Password"  # nosec B105 - wire enum label, not a credential
    CERTIFICATE = "Certificate"
    TOKEN = "Token"  # nosec B105 - wire enum label, not a credential


class WireLoginRevoke(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    login: str


class WireLoginRevoked(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    login: str
    revoked_ms: Annotated[int, Field(ge=0)]


CreateUserRequestGroups = Annotated[list[str], AfterValidator(_eg_unique_items)]


CreateUserRequestRoles = Annotated[list[str], AfterValidator(_eg_unique_items)]


DirectoryGroupMembers = Annotated[list[str], AfterValidator(_eg_unique_items)]


GroupRecordRoles = Annotated[list[str], AfterValidator(_eg_unique_items)]


GroupUpsertRoles = Annotated[list[str], AfterValidator(_eg_unique_items)]


IdentityEvent = (
    str
    | Literal["rbac_identity_registered"]
    | Literal["rbac_policy_changed"]
    | Literal["access_denied"]
    | Literal["imported"]
    | Literal["change_proposed"]
    | Literal["user_provisioned"]
    | Literal["mfa_removed"]
    | Literal["password_reset_requested"]
    | Literal["system_identity_repaired"]
    | Literal["wire_login_granted"]
    | Literal["wire_login_revoked"]
    | Literal["approval_key_registered"]
    | Literal["approval_key_revoked"]
    | Literal["initialized"]
    | Literal["mode_transition"]
    | Literal["policy_updated"]
    | Literal["user_created"]
    | Literal["user_updated"]
    | Literal["user_status_changed"]
    | Literal["user_unlocked"]
    | Literal["password_set"]
    | Literal["password_changed"]
    | Literal["login_succeeded"]
    | Literal["login_failed"]
    | Literal["login_throttled"]
    | Literal["session_revoked"]
    | Literal["token_issued"]
    | Literal["token_redeemed"]
    | Literal["api_key_issued"]
    | Literal["api_key_used"]
    | Literal["api_key_revoked"]
    | Literal["issuer_key_rotated"]
    | Literal["scim_client_changed"]
    | Literal["mfa_enrolled"]
    | Literal["mfa_verified"]
    | Literal["mfa_failed"]
    | Literal["recovery_codes_set"]
    | Literal["role_changed"]
    | Literal["group_changed"]
    | Literal["idp_changed"]
    | Literal["identity_linked"]
    | Literal["identity_unlinked"]
    | Literal["change_approved"]
    | Literal["change_revoked"]
    | Literal["change_consumed"]
    | Literal["user_deprovisioned"]
    | Literal["directory_group_changed"]
    | Literal["delegation_recorded"]
    | Literal["delegation_revoked"]
    | Literal["policy_bound"]
    | Literal["policy_unbound"]
)


LocalFallback = str | Literal["break_glass"] | Literal["off"] | Literal["full"]


RegistrationPolicy = (
    str
    | Literal["admin_only"]
    | Literal["open"]
    | Literal["invite"]
    | Literal["disabled"]
)


RoleRecordScopes = Annotated[list[str], AfterValidator(_eg_unique_items)]


RoleUpsertScopes = Annotated[list[str], AfterValidator(_eg_unique_items)]


Secret = str


class DelegationKind(str, Enum):
    TOOL_TASK = "tool_task"
    AGENT_RUN = "agent_run"


class DelegationRecord(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    expires_at: Annotated[int, Field(ge=0)]
    kind: DelegationKind = DelegationKind.TOOL_TASK
    operations: list[str] = Field(default_factory=list)
    principal: str
    revoked_at: Annotated[int, Field(ge=0)] | None = None
    run_id: str | None = None
    tenant: str
    tool: str


class DelegationRecordWrite(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    record: DelegationRecord
    work_item_id: str


class PolicyBundleScopeGraphBody(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    graph: str


class PolicyBundleScopeGraph(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    graph: PolicyBundleScopeGraphBody


PolicyBundleScope = Literal["tenant"] | PolicyBundleScopeGraph


class PolicyRule(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    action: RbacAction
    effect: GrantEffect
    principal_group: str
    resource_scope: ResourceSelector


class PolicyRuleBundle(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    bundle_id: str
    rules: list[PolicyRule]
    schema_version: Annotated[int, Field(ge=0)]
    scope: PolicyBundleScope


class DelegationStanding(str, Enum):
    ACTIVE = "active"
    EXPIRED = "expired"
    REVOKED = "revoked"


class DelegationState(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    holds_tool_scope: bool
    principal_active: bool
    record: DelegationRecord
    standing: DelegationStanding


class AuthorizationDigestChange(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    from_: str | None = Field(None, alias="from")
    to: str | None = None
