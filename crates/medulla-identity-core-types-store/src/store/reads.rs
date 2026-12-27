//! The operations that change nothing, answered from a shared store.
//!
//! [`IdentityStore::read`] takes `&self`, so an answer given here cannot be a write that was
//! marked as a read: a caller needs no write lock and no copy of the store for it. An operation
//! that has something to write is not answered here (`None`), and [`IdentityStore::apply`] is its
//! way. That holds for two operations case by case: resolving a session and proving an API key
//! are reads until the stamp of their last use is due (MEDULLA-IDENTITY-R781).

use medulla_identity_core_types::identity::ops::{
    AccessOp, ConfigOp, CredentialOp, IdentityOp, IdpOp, MfaOp, SessionOp, TokenOp, UserOp,
};
use medulla_identity_core_types::identity::policy_bundle::PolicyBundleOp;
use medulla_identity_core_types::identity::stamp::IdentityStamp;
use medulla_identity_core_types::identity::views::{IdentityReply, SessionView};
use medulla_identity_core_types::identity::IdentityRefusal;

use super::{link_key, ApplyContext, IdentityStore};

impl IdentityStore {
    /// Authorize `op` and answer it, when it has nothing to write; `None` when it has.
    ///
    /// Authority and answer come from this one state of the store. A refusal is the refusal
    /// [`Self::apply`] gives.
    pub fn read(
        &self,
        op: &IdentityOp,
        stamp: &IdentityStamp,
        ctx: &ApplyContext<'_>,
    ) -> Result<Option<IdentityReply>, IdentityRefusal> {
        if !may_be_a_read(op) {
            return Ok(None);
        }
        self.authorize(op, stamp, ctx.classifier, ctx.engine)?;
        self.require_initialized()?;
        self.answer(op, stamp, ctx)
    }

    /// The answer of an authorized operation that has nothing to write.
    pub(super) fn answer(
        &self,
        op: &IdentityOp,
        stamp: &IdentityStamp,
        ctx: &ApplyContext<'_>,
    ) -> Result<Option<IdentityReply>, IdentityRefusal> {
        let reply = match op {
            IdentityOp::Config(op) => match op {
                ConfigOp::Get => IdentityReply::Config(self.require_initialized()?.clone()),
                ConfigOp::Audit { request } => self.audit_page(request)?,
                ConfigOp::ExportSql => IdentityReply::Sql(
                    medulla_identity_core_types::identity::sql_dump::render_dump(
                        &self.sql_relations(),
                    ),
                ),
                _ => return Ok(None),
            },
            IdentityOp::User(op) => match op {
                UserOp::Get { request } => {
                    IdentityReply::User(self.view_with_standing(&request.id, ctx.classifier)?)
                }
                UserOp::List { request } => IdentityReply::Users(self.list_users(request)),
                UserOp::ListHolders { request } => {
                    IdentityReply::Holders(self.list_holders(request, ctx.classifier))
                }
                UserOp::Resolve { request } => {
                    IdentityReply::Resolution(self.resolve(&request.id, ctx.classifier)?)
                }
                _ => return Ok(None),
            },
            IdentityOp::Credential(CredentialOp::InspectApprovalKey { request }) => {
                self.inspect_approval_key(request, stamp, ctx.now_ms)?
            }
            IdentityOp::Session(op) => return self.answer_session(op, stamp, ctx),
            IdentityOp::Token(op) => return self.answer_token(op, stamp, ctx),
            IdentityOp::Mfa(MfaOp::WebauthnCredentials { .. }) => {
                self.webauthn_credentials(stamp, ctx.now_ms)?
            }
            IdentityOp::Access(AccessOp::ListRoles) => {
                IdentityReply::Roles(self.roles.values().cloned().collect())
            }
            IdentityOp::Access(AccessOp::ListGroups) => {
                IdentityReply::Groups(self.groups.values().cloned().collect())
            }
            IdentityOp::Idp(op) => match op {
                IdpOp::ResolveLink { request } => IdentityReply::LinkedPrincipal {
                    principal_id: self
                        .links
                        .get(&link_key(&request.idp_id, &request.subject))
                        .map(|link| link.principal_id.clone()),
                },
                IdpOp::List => IdentityReply::Idps(self.idps.values().cloned().collect()),
                IdpOp::ListProvisioned { request } => self.list_provisioned(request)?,
                IdpOp::ListDirectoryGroups { request } => self.list_directory_groups(request)?,
                _ => return Ok(None),
            },
            IdentityOp::Policy(PolicyBundleOp::Validate { bundle }) => {
                self.validated_policy(bundle)?
            }
            IdentityOp::Credential(_)
            | IdentityOp::Mfa(_)
            | IdentityOp::Access(_)
            | IdentityOp::Policy(_)
            | IdentityOp::Delegation(_)
            | IdentityOp::WireLogin(_) => return Ok(None),
        };
        Ok(Some(reply))
    }

    fn answer_session(
        &self,
        op: &SessionOp,
        stamp: &IdentityStamp,
        ctx: &ApplyContext<'_>,
    ) -> Result<Option<IdentityReply>, IdentityRefusal> {
        Ok(match op {
            SessionOp::Resolve { request } => {
                let (resolution, due) = self.session_resolution(stamp, ctx)?;
                let touches = due.is_some() && request.refresh.unwrap_or(true);
                (!touches).then_some(IdentityReply::Resolution(resolution))
            }
            SessionOp::InspectReference {
                session_ref,
                tenant,
            } => Some(self.inspect_session_reference(session_ref, tenant, stamp, ctx)?),
            SessionOp::Liveness {
                session_ref,
                tenant,
            } => Some(IdentityReply::SessionLiveness(self.session_liveness(
                session_ref,
                tenant,
                stamp,
                ctx.now_ms,
            )?)),
            SessionOp::List { request } => Some(IdentityReply::Sessions(
                self.sessions
                    .values()
                    .filter(|session| session.principal_id == request.id)
                    .map(SessionView::of)
                    .collect(),
            )),
            _ => None,
        })
    }

    fn answer_token(
        &self,
        op: &TokenOp,
        stamp: &IdentityStamp,
        ctx: &ApplyContext<'_>,
    ) -> Result<Option<IdentityReply>, IdentityRefusal> {
        Ok(match op {
            TokenOp::VerifyApiKey { request } => {
                let (resolution, due) = self.api_key_resolution(&request.key_id, stamp, ctx)?;
                (!due).then_some(IdentityReply::Resolution(resolution))
            }
            TokenOp::ListApiKeys { request } => Some(self.list_api_keys(&request.id)),
            TokenOp::ReadIssuerKeys => Some(self.read_issuer_keys(ctx.now_ms)),
            TokenOp::ListScimClients => Some(self.list_scim_clients()),
            TokenOp::GetScimClient { request } => Some(self.get_scim_client(&request.id)?),
            TokenOp::VerifyScimClient { request } => {
                Some(self.verify_scim_client(&request.client_id, stamp, ctx.now_ms)?)
            }
            _ => None,
        })
    }
}

/// Whether `op` is a read, or one of the two that are a read until a stamp is due.
fn may_be_a_read(op: &IdentityOp) -> bool {
    !op.is_mutation()
        || matches!(
            op,
            IdentityOp::Session(SessionOp::Resolve { .. })
                | IdentityOp::Token(TokenOp::VerifyApiKey { .. })
        )
}
