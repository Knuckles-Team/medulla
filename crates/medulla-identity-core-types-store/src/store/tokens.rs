//! One-time tokens and API keys. Both are caller-generated high-entropy
//! secrets; only their SHA-256 hashes (stamped at the boundary) are stored.

use std::collections::BTreeSet;

use super::{digest_hex, ApplyContext, IdentityStore};
use medulla_identity_core_types::identity::audit::IdentityEvent;
use medulla_identity_core_types::identity::model::{
    ApiKeyRecord, OneTimeToken, TokenPurpose, UserKind, UserStatus,
};
use medulla_identity_core_types::identity::ops::TokenOp;
use medulla_identity_core_types::identity::requests::{
    ApiKeyIssue, AssertionRegister, OneTimeTokenIssue, PasswordResetIssue, TokenRedeem,
};
use medulla_identity_core_types::identity::scope::ScopeClassifier;
use medulla_identity_core_types::identity::stamp::IdentityStamp;
use medulla_identity_core_types::identity::text::identifier;
use medulla_identity_core_types::identity::views::{IdentityReply, ResetDelivery};
use medulla_identity_core_types::identity::{
    normalize_username, IdentityRefusal, MAX_API_KEYS_PER_USER, MAX_API_KEY_LIFETIME_MS,
    MAX_ONE_TIME_TOKENS, MAX_ONE_TIME_TOKEN_LIFETIME_MS,
};
use medulla_identity_core_types::identity::{
    MAX_ASSERTION_IDS, MAX_ASSERTION_LIFETIME_MS, MAX_LOGIN_STATE_LIFETIME_MS,
};

/// The throttle key of self-service reset requests for one username: a
/// one-way digest, so the table never holds a typed-in username.
fn reset_throttle_key(username: &str) -> String {
    format!(
        "reset:{}",
        digest_hex(b"eg/identity-reset-throttle/v1\0", username)
    )
}

/// Which purposes must name a principal.
fn purpose_names_principal(purpose: TokenPurpose) -> bool {
    match purpose {
        TokenPurpose::CredentialReset
        | TokenPurpose::EmailVerify
        | TokenPurpose::LinkClaim
        | TokenPurpose::AdminReset => true,
        TokenPurpose::Invite | TokenPurpose::LoginState => false,
    }
}

impl IdentityStore {
    pub(super) fn apply_token(
        &mut self,
        op: &TokenOp,
        stamp: &IdentityStamp,
        ctx: &ApplyContext<'_>,
    ) -> Result<IdentityReply, IdentityRefusal> {
        match op {
            TokenOp::IssueOneTime { request } => self.issue_one_time(request, stamp, ctx),
            TokenOp::RedeemOneTime { request } => self.redeem_one_time(request, stamp, ctx.now_ms),
            TokenOp::IssueApiKey { request } => self.issue_api_key(request, stamp, ctx),
            TokenOp::VerifyApiKey { request } => {
                let resolution = self.use_api_key(&request.key_id, stamp, ctx)?;
                Ok(IdentityReply::Resolution(resolution))
            }
            TokenOp::RevokeApiKey { request } => {
                self.revoke_api_key(&request.id, stamp, ctx.now_ms)
            }
            TokenOp::IssuePasswordReset { request } => {
                self.issue_password_reset(request, stamp, ctx.now_ms)
            }
            TokenOp::IssueApiKeyAdmin { request } => self.issue_api_key_admin(request, stamp, ctx),
            TokenOp::RotateIssuerKey { request } => self.rotate_issuer_key(request, stamp, ctx),
            TokenOp::CreateScimClient { request } => self.create_scim_client(request, stamp, ctx),
            TokenOp::UpdateScimClient { request } => self.update_scim_client(request, stamp, ctx),
            TokenOp::DeleteScimClient { request } => {
                self.delete_scim_client(&request.id, stamp, ctx.now_ms)
            }
            TokenOp::IssueAdminReset { request } => self.issue_admin_reset(request, stamp, ctx),
            TokenOp::RegisterLoginState { request } => {
                self.register_login_state(request.ttl_ms, stamp, ctx.now_ms)
            }
            TokenOp::ConsumeLoginState { .. } => self.consume_login_state(stamp, ctx.now_ms),
            TokenOp::RegisterAssertion { request } => self.register_assertion(request, ctx.now_ms),
            // Answered by `reads`.
            TokenOp::ListApiKeys { .. }
            | TokenOp::ReadIssuerKeys
            | TokenOp::ListScimClients
            | TokenOp::GetScimClient { .. }
            | TokenOp::VerifyScimClient { .. } => Err(IdentityRefusal::InvalidRequest),
        }
    }

    fn revoke_api_key(
        &mut self,
        key_id: &str,
        stamp: &IdentityStamp,
        now_ms: u64,
    ) -> Result<IdentityReply, IdentityRefusal> {
        let key = self
            .api_keys
            .get_mut(key_id)
            .ok_or(IdentityRefusal::NotFound)?;
        let changed = key.revoked_at_ms.is_none();
        key.revoked_at_ms.get_or_insert(now_ms);
        self.audit_event(stamp, now_ms, IdentityEvent::ApiKeyRevoked, Some(key_id));
        Ok(IdentityReply::Done { changed })
    }

    /// Hold the pre-login state of one OIDC sign-in (MEDULLA-IDENTITY-R750). The boundary
    /// hashed `state` and sealed the nonce and PKCE verifier; the record names no principal and
    /// expires `ttl_ms` after the apply clock.
    fn register_login_state(
        &mut self,
        ttl_ms: u64,
        stamp: &IdentityStamp,
        now_ms: u64,
    ) -> Result<IdentityReply, IdentityRefusal> {
        if !(1..=MAX_LOGIN_STATE_LIFETIME_MS).contains(&ttl_ms) {
            return Err(IdentityRefusal::InvalidRequest);
        }
        let hash = stamp.token_hash(0)?.to_string();
        let sealed = stamp
            .sealed_secret
            .clone()
            .ok_or(IdentityRefusal::Unstamped)?;
        self.prune_one_time(now_ms)?;
        self.insert_one_time(OneTimeToken {
            token_hash: hash,
            purpose: TokenPurpose::LoginState,
            principal_id: None,
            expires_at_ms: now_ms.saturating_add(ttl_ms),
            used_at_ms: None,
            created_by: stamp.actor.principal_id.clone(),
            sealed_payload: Some(sealed),
        })?;
        self.audit_event(stamp, now_ms, IdentityEvent::TokenIssued, None);
        Ok(IdentityReply::Done { changed: true })
    }

    /// Spend the state of one OIDC sign-in once and answer its sealed payload. An unknown, spent
    /// and expired state refuse alike (`IDENTITY_TOKEN_SPENT`), and the payload leaves the record
    /// with the spend.
    fn consume_login_state(
        &mut self,
        stamp: &IdentityStamp,
        now_ms: u64,
    ) -> Result<IdentityReply, IdentityRefusal> {
        let hash = stamp.token_hash(0)?.to_string();
        self.spend_token(&hash, TokenPurpose::LoginState, stamp, now_ms)?;
        let sealed = self
            .one_time
            .get_mut(&hash)
            .and_then(|token| token.sealed_payload.take())
            .ok_or(IdentityRefusal::TokenSpent)?;
        self.audit_event(stamp, now_ms, IdentityEvent::TokenRedeemed, None);
        Ok(IdentityReply::LoginStateSealed { sealed })
    }

    /// Remember one SAML assertion id until its `NotOnOrAfter` and refuse it a second time
    /// (MEDULLA-IDENTITY-R751). The register-if-new check and the insert are one apply, so two
    /// concurrent presentations of the same assertion cannot both pass.
    fn register_assertion(
        &mut self,
        request: &AssertionRegister,
        now_ms: u64,
    ) -> Result<IdentityReply, IdentityRefusal> {
        let id = request.assertion_id.trim();
        let window = now_ms.saturating_add(MAX_ASSERTION_LIFETIME_MS);
        if id.is_empty()
            || id.len() > 512
            || request.not_on_or_after_ms <= now_ms
            || request.not_on_or_after_ms > window
        {
            return Err(IdentityRefusal::InvalidRequest);
        }
        if !self.idps.contains_key(&request.idp_id) {
            return Err(IdentityRefusal::NotFound);
        }
        self.assertions.retain(|_, until| *until > now_ms);
        let key = digest_hex(
            b"eg/identity-assertion/v1\0",
            &format!("{}\0{id}", request.idp_id),
        );
        if self.assertions.contains_key(&key) {
            return Err(IdentityRefusal::Replay);
        }
        if self.assertions.len() >= MAX_ASSERTION_IDS {
            return Err(IdentityRefusal::Full);
        }
        self.assertions.insert(key, request.not_on_or_after_ms);
        Ok(IdentityReply::Done { changed: true })
    }

    /// Drop spent and expired tokens; refuse when the table is still full.
    pub(super) fn prune_one_time(&mut self, now_ms: u64) -> Result<(), IdentityRefusal> {
        self.one_time
            .retain(|_, token| token.used_at_ms.is_none() && token.expires_at_ms > now_ms);
        if self.one_time.len() >= MAX_ONE_TIME_TOKENS {
            return Err(IdentityRefusal::Full);
        }
        Ok(())
    }

    pub(super) fn insert_one_time(&mut self, token: OneTimeToken) -> Result<(), IdentityRefusal> {
        if self.one_time.contains_key(&token.token_hash) {
            return Err(IdentityRefusal::Collision);
        }
        self.one_time.insert(token.token_hash.clone(), token);
        Ok(())
    }

    /// A signed-out user's reset link. Every validation and the throttle
    /// run BEFORE the account is looked up, and every account that cannot
    /// receive a link (unknown, no e-mail, not an active or pending-reset
    /// human, no local sign-in in this mode, throttled) answers the same
    /// `email: None`: the answer never tells whether an account exists. A new
    /// link replaces the principal's outstanding ones.
    fn issue_password_reset(
        &mut self,
        request: &PasswordResetIssue,
        stamp: &IdentityStamp,
        now_ms: u64,
    ) -> Result<IdentityReply, IdentityRefusal> {
        if !(1..=MAX_ONE_TIME_TOKEN_LIFETIME_MS).contains(&request.ttl_ms) {
            return Err(IdentityRefusal::InvalidRequest);
        }
        let hash = stamp.token_hash(0)?.to_string();
        self.prune_one_time(now_ms)?;
        let name =
            normalize_username(&request.username).unwrap_or_else(|_| request.username.clone());
        let key = reset_throttle_key(&name);
        let throttled = self.throttled_until(&key, now_ms).is_some();
        self.record_failure(key, now_ms);
        let target = self.reset_target(&name).filter(|_| !throttled);
        self.audit_event(
            stamp,
            now_ms,
            IdentityEvent::PasswordResetRequested,
            target.as_ref().map(|(principal, _)| principal.as_str()),
        );
        let Some((principal, email)) = target else {
            return Ok(IdentityReply::ResetDelivery(ResetDelivery { email: None }));
        };
        self.one_time.retain(|_, token| {
            token.purpose != TokenPurpose::CredentialReset
                || token.principal_id.as_deref() != Some(principal.as_str())
        });
        self.insert_one_time(OneTimeToken {
            token_hash: hash,
            purpose: TokenPurpose::CredentialReset,
            principal_id: Some(principal),
            expires_at_ms: now_ms.saturating_add(request.ttl_ms),
            used_at_ms: None,
            created_by: stamp.actor.principal_id.clone(),
            sealed_payload: None,
        })?;
        Ok(IdentityReply::ResetDelivery(ResetDelivery {
            email: Some(email),
        }))
    }

    /// The principal and e-mail a self-service reset may reach.
    fn reset_target(&self, username: &str) -> Option<(String, String)> {
        let principal = self.usernames.get(username)?;
        let user = self.users.get(principal)?;
        let eligible = user.kind == UserKind::Human
            && matches!(user.status, UserStatus::Active | UserStatus::PendingReset)
            && self.local_sign_in_allowed(principal);
        let email = user.email.clone().filter(|_| eligible)?;
        Some((principal.clone(), email))
    }

    /// Issue a token for an administrator's live session. Token hash 0 is
    /// the session; hash 1 is the new token.
    fn issue_one_time(
        &mut self,
        request: &OneTimeTokenIssue,
        stamp: &IdentityStamp,
        ctx: &ApplyContext<'_>,
    ) -> Result<IdentityReply, IdentityRefusal> {
        let issuer = self.admin_subject(stamp, ctx)?;
        let now_ms = ctx.now_ms;
        let lifetime_ok = (1..=MAX_ONE_TIME_TOKEN_LIFETIME_MS).contains(&request.ttl_ms);
        if !lifetime_ok
            || purpose_names_principal(request.purpose) != request.principal_id.is_some()
        {
            return Err(IdentityRefusal::InvalidRequest);
        }
        if let Some(principal) = &request.principal_id {
            self.users.get(principal).ok_or(IdentityRefusal::NotFound)?;
        }
        let hash = stamp.token_hash(1)?.to_string();
        self.prune_one_time(now_ms)?;
        self.insert_one_time(OneTimeToken {
            token_hash: hash,
            purpose: request.purpose,
            principal_id: request.principal_id.clone(),
            expires_at_ms: now_ms.saturating_add(request.ttl_ms),
            used_at_ms: None,
            created_by: issuer,
            sealed_payload: None,
        })?;
        self.audit_event(
            stamp,
            now_ms,
            IdentityEvent::TokenIssued,
            request.principal_id.as_deref(),
        );
        Ok(IdentityReply::Done { changed: true })
    }

    /// Spend a token exactly once, for exactly its purpose. A reset checks
    /// its password-policy snapshot before consuming any authority.
    fn spend_token(
        &mut self,
        hash: &str,
        purpose: TokenPurpose,
        stamp: &IdentityStamp,
        now_ms: u64,
    ) -> Result<Option<String>, IdentityRefusal> {
        let token = self.one_time.get(hash).ok_or(IdentityRefusal::TokenSpent)?;
        let usable =
            token.purpose == purpose && token.used_at_ms.is_none() && now_ms < token.expires_at_ms;
        if !usable {
            return Err(IdentityRefusal::TokenSpent);
        }
        let principal = token.principal_id.clone();
        if matches!(
            purpose,
            TokenPurpose::CredentialReset | TokenPurpose::AdminReset
        ) {
            let principal = principal
                .as_deref()
                .ok_or(IdentityRefusal::InvalidRequest)?;
            self.replacement_password_hash(stamp, principal)?;
        }
        self.one_time
            .get_mut(hash)
            .ok_or(IdentityRefusal::TokenSpent)?
            .used_at_ms = Some(now_ms);
        Ok(principal)
    }

    fn redeem_one_time(
        &mut self,
        request: &TokenRedeem,
        stamp: &IdentityStamp,
        now_ms: u64,
    ) -> Result<IdentityReply, IdentityRefusal> {
        let hash = stamp.token_hash(0)?.to_string();
        let principal = self.spend_token(&hash, request.purpose, stamp, now_ms)?;
        match (request.purpose, principal) {
            (TokenPurpose::CredentialReset | TokenPurpose::AdminReset, Some(principal)) => {
                let new_hash = stamp.new_password_hash()?.to_string();
                self.store_password(&principal, &new_hash, false, now_ms);
                self.revoke_principal_sessions(&principal, now_ms, "password_reset");
                self.audit_event(
                    stamp,
                    now_ms,
                    IdentityEvent::TokenRedeemed,
                    Some(&principal),
                );
                Ok(IdentityReply::Principal {
                    principal_id: principal,
                })
            }
            (TokenPurpose::LinkClaim, Some(principal)) => {
                let link = request
                    .link
                    .as_ref()
                    .ok_or(IdentityRefusal::InvalidRequest)?;
                self.link(&link.idp_id, &link.subject, &principal, stamp, now_ms)?;
                Ok(IdentityReply::Principal {
                    principal_id: principal,
                })
            }
            (TokenPurpose::EmailVerify | TokenPurpose::Invite, principal) => {
                self.audit_event(
                    stamp,
                    now_ms,
                    IdentityEvent::TokenRedeemed,
                    principal.as_deref(),
                );
                Ok(IdentityReply::Done { changed: true })
            }
            (
                TokenPurpose::CredentialReset | TokenPurpose::AdminReset | TokenPurpose::LinkClaim,
                None,
            ) => Err(IdentityRefusal::InvalidRequest),
            // A login state is spent by `consume_login_state` alone, which answers its payload.
            (TokenPurpose::LoginState, _) => Err(IdentityRefusal::InvalidRequest),
        }
    }

    fn issue_api_key(
        &mut self,
        request: &ApiKeyIssue,
        stamp: &IdentityStamp,
        ctx: &ApplyContext<'_>,
    ) -> Result<IdentityReply, IdentityRefusal> {
        self.admin_subject(stamp, ctx)?;
        let secret_hash = stamp.token_hash(1)?.to_string();
        self.insert_api_key(
            &request.principal_id,
            &request.key_id,
            &request.scopes,
            request.ttl_ms,
            secret_hash,
            stamp,
            ctx,
        )
    }

    /// The one API-key insert: the session-backed and the direct administrator issue both end
    /// here, so the same validation, bounds and audit apply (MEDULLA-IDENTITY-R730).
    #[allow(clippy::too_many_arguments)]
    pub(super) fn insert_api_key(
        &mut self,
        principal_id: &str,
        key_id: &str,
        scopes: &BTreeSet<String>,
        ttl_ms: u64,
        secret_hash: String,
        stamp: &IdentityStamp,
        ctx: &ApplyContext<'_>,
    ) -> Result<IdentityReply, IdentityRefusal> {
        identifier(key_id)?;
        let lifetime_ok = (1..=MAX_API_KEY_LIFETIME_MS).contains(&ttl_ms);
        if !lifetime_ok || scopes.is_empty() {
            return Err(IdentityRefusal::InvalidRequest);
        }
        if self.api_keys.contains_key(key_id) {
            return Err(IdentityRefusal::Collision);
        }
        let owned = self.api_key_scopes_allowed(principal_id, scopes, ctx.classifier)?;
        if !owned {
            return Err(IdentityRefusal::ClassViolation);
        }
        let live = self
            .api_keys
            .values()
            .filter(|key| key.principal_id == principal_id && key.revoked_at_ms.is_none())
            .count();
        if live >= MAX_API_KEYS_PER_USER {
            return Err(IdentityRefusal::Full);
        }
        self.api_keys.insert(
            key_id.to_string(),
            ApiKeyRecord {
                key_id: key_id.to_string(),
                principal_id: principal_id.to_string(),
                secret_hash,
                scopes: scopes.clone(),
                created_at_ms: ctx.now_ms,
                expires_at_ms: ctx.now_ms.saturating_add(ttl_ms),
                last_used_at_ms: None,
                revoked_at_ms: None,
            },
        );
        self.audit_event(stamp, ctx.now_ms, IdentityEvent::ApiKeyIssued, Some(key_id));
        Ok(IdentityReply::Done { changed: true })
    }

    /// Whether every scope is one an API key may carry AND the owner holds.
    fn api_key_scopes_allowed(
        &self,
        principal_id: &str,
        scopes: &BTreeSet<String>,
        classifier: &dyn ScopeClassifier,
    ) -> Result<bool, IdentityRefusal> {
        let owner = self.resolve(principal_id, classifier)?;
        Ok(scopes.iter().all(|scope| {
            owner.scopes.contains(scope)
                && classifier
                    .class_of(scope)
                    .is_some_and(|class| class.allows_api_key())
        }))
    }

    /// Verify a key and answer its owner's resolution NARROWED to the key's
    /// scopes as they stand now: an owner who lost a scope narrows the key.
    fn use_api_key(
        &mut self,
        key_id: &str,
        stamp: &IdentityStamp,
        ctx: &ApplyContext<'_>,
    ) -> Result<medulla_identity_core_types::identity::PrincipalResolution, IdentityRefusal> {
        let (resolution, due) = self.api_key_resolution(key_id, stamp, ctx)?;
        if due {
            if let Some(key) = self.api_keys.get_mut(key_id) {
                key.last_used_at_ms = Some(ctx.now_ms);
            }
            self.audit_event(stamp, ctx.now_ms, IdentityEvent::ApiKeyUsed, Some(key_id));
        }
        Ok(resolution)
    }

    /// What a proven API key resolves to, and whether the stamp of its last use is due.
    pub(super) fn api_key_resolution(
        &self,
        key_id: &str,
        stamp: &IdentityStamp,
        ctx: &ApplyContext<'_>,
    ) -> Result<
        (
            medulla_identity_core_types::identity::PrincipalResolution,
            bool,
        ),
        IdentityRefusal,
    > {
        let hash = stamp.token_hash(0)?;
        let key = self.api_keys.get(key_id).ok_or(IdentityRefusal::NotFound)?;
        let usable = key.secret_hash == hash
            && key.revoked_at_ms.is_none()
            && ctx.now_ms < key.expires_at_ms
            && self.is_active(&key.principal_id);
        if !usable {
            return Err(IdentityRefusal::NotFound);
        }
        let mut resolution = self.resolve(&key.principal_id, ctx.classifier)?;
        resolution.scopes = resolution
            .scopes
            .intersection(&key.scopes)
            .cloned()
            .collect();
        resolution.scopes.retain(|scope| {
            ctx.classifier
                .class_of(scope)
                .is_some_and(|class| class.allows_api_key())
        });
        let due = key
            .last_used_at_ms
            .is_none_or(|used| ctx.now_ms >= used.saturating_add(super::TOUCH_GRANULARITY_MS));
        Ok((resolution, due))
    }

    pub(crate) fn revoke_principal_api_keys(&mut self, principal_id: &str, now_ms: u64) {
        for key in self.api_keys.values_mut() {
            if key.principal_id == principal_id {
                key.revoked_at_ms.get_or_insert(now_ms);
            }
        }
    }
}
