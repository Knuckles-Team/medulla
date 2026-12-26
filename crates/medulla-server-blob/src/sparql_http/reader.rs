//! Who reads over HTTP, and what of a graph it reads (MEDULLA-FEDERATED-QUERY-R740.7).

use std::sync::Arc;

use medulla_graph_core::graph::GraphCore;
use medulla_identity_core_types::acl::{AccessCheck, RequestContextClaims};
use medulla_isolation::isolation::{AccessLevel, IsolationLayer};
use medulla_protocol_contracts::support_04::GraphType;
use medulla_server_api::state::ServerState;
use medulla_server_auth::access::{check_graph_access, importing, principal_may_access};
use medulla_server_authentication::auth::BearerCredential;
use medulla_server_request_context::carrier::GraphReadAuthority;
use medulla_server_request_identity::authority_context::VerifiedRequestContext;
use medulla_server_request_identity::oidc::VerifiedTokenClaims;
use medulla_server_request_identity::server_context::ServerContext;

/// The verified sender of a read over HTTP.
pub(super) struct Reader {
    context: VerifiedRequestContext,
    /// The holder of the shared token needs no grant for a graph: the operator set the token for
    /// that. Its rows are those of the fixed service, like every other reader's.
    shared_token: bool,
}

/// One graph and the reader's right to its rows.
#[derive(Clone)]
pub(super) struct ReadableGraph {
    core: Arc<GraphCore>,
    authority: GraphReadAuthority,
}

impl Reader {
    /// The sender `authorization` proves, or `None` for no, a wrong or a foreign credential and
    /// for a person whose token does not carry the right to query.
    pub(super) fn of(
        server: &ServerContext,
        credential: Option<&BearerCredential>,
        authorization: &str,
        service: &str,
    ) -> Option<Self> {
        match credential? {
            BearerCredential::Jwt(validator) => {
                let token = authorization.strip_prefix("Bearer ")?.trim();
                let claims = validator.validate_claims(token)?;
                let context = person_of(server, claims)
                    .inspect_err(|reason| tracing::warn!(%reason, "identity token refused"))
                    .ok()?;
                context.allows_method("sparql:read", false).then_some(Self {
                    context,
                    shared_token: false,
                })
            }
            shared @ BearerCredential::Static(_) => shared
                .verify(authorization)
                .then(|| Self::shared_token(server, service))
                .flatten(),
        }
    }

    /// The holder of the shared token, as the fixed service `service`. The caller has verified
    /// the token.
    pub(super) fn shared_token(server: &ServerContext, service: &str) -> Option<Self> {
        let scopes = &["kg:read"];
        VerifiedRequestContext::authenticated_fixed_service_actor(server, service, scopes)
            .ok()
            .map(|context| Self {
                context,
                shared_token: true,
            })
    }

    /// Whether the reader may read the graph `name`, which the request names. A graph it may not
    /// read answers as one that does not exist. Asks the catalog, so no graph is opened for the
    /// answer.
    pub(super) fn may_read(&self, state: &ServerState, name: &str) -> bool {
        state.registry.catalog_record(name).is_some_and(|graph| {
            self.may_open(
                &state.isolation,
                name,
                graph.graph_type,
                graph.owner.as_deref(),
                graph.importing.as_deref(),
            )
        })
    }

    /// The names of all graphs the reader may read. The request does not name the others, so
    /// they are no denied access and none is recorded.
    pub(super) fn readable_graphs(&self, state: &ServerState) -> Vec<String> {
        let readable = |name: &str| {
            state.registry.catalog_record(name).is_some_and(|graph| {
                !importing::hides(graph.importing.as_deref())
                    && (self.shared_token
                        || principal_may_access(
                            &state.isolation,
                            self.context.agent_id(),
                            name,
                            graph.graph_type,
                            graph.owner.as_deref(),
                            AccessCheck::Read,
                        ))
            })
        };
        let all = state.registry.list().into_iter().map(|(name, _)| name);
        all.filter(|name| readable(name)).collect()
    }

    /// The loaded graph `name` as the reader may see it now; `None` when it does not exist or may
    /// not be read. The right is asked again here: the graph can be another one since
    /// [`Self::may_read`].
    pub(super) fn open(
        &self,
        state: &ServerState,
        name: &str,
    ) -> Result<Option<ReadableGraph>, String> {
        let Some(entry) = state.registry.loaded(name)? else {
            return Ok(None);
        };
        if !self.may_open(
            &state.isolation,
            name,
            entry.graph_type,
            entry.owner.as_deref(),
            entry.importing.as_deref(),
        ) {
            return Ok(None);
        }
        let authority = GraphReadAuthority::from_verified(&self.context, &state.isolation)?;
        authority.attach_source(&entry.core);
        // MEDULLA-FEDERATED-QUERY-R706.13: this protocol applies no query policy of the graph.
        if let Some(refusal) = authority.policy_refusal(&entry.core, name) {
            return Err(refusal);
        }
        Ok(Some(ReadableGraph {
            core: Arc::clone(&entry.core),
            authority,
        }))
    }

    fn may_open(
        &self,
        isolation: &IsolationLayer,
        name: &str,
        graph_type: GraphType,
        owner: Option<&str>,
        import: Option<&str>,
    ) -> bool {
        if self.shared_token {
            return !importing::hides(import);
        }
        check_graph_access(
            isolation,
            Some(self.context.agent_id()),
            name,
            graph_type,
            owner,
            import,
            AccessLevel::Read,
        )
        .is_ok()
    }
}

impl ReadableGraph {
    /// The rows the reader may see. This can copy the graph: call it off the async threads.
    pub(super) fn rows(&self) -> Arc<GraphCore> {
        self.authority.project_core(&self.core)
    }
}

/// The person a verified identity token names, with what the token itself grants. Only its scopes
/// are scopes: its roles also hold those of other clients of the issuer, which grant nothing here.
/// A token of another tenant, or of none, is refused.
fn person_of(
    server: &ServerContext,
    token: VerifiedTokenClaims,
) -> Result<VerifiedRequestContext, String> {
    let policy = server.request_policy()?;
    let subject = token.subject.trim().to_string();
    if subject.is_empty() {
        return Err("the identity token names no subject".to_string());
    }
    let internal = medulla_types::tenant_identity::is_internal_form(&policy.expected_tenant);
    if internal || token.tenant.as_deref() != Some(policy.expected_tenant.as_str()) {
        return Err("the identity token is not of this tenant".to_string());
    }
    let mut roles: Vec<String> = token.roles.into_iter().collect();
    roles.sort_unstable();
    let mut scopes: Vec<String> = token.scopes.into_iter().collect();
    scopes.sort_unstable();
    let session = format!("identity-token:{subject}");
    let claims = RequestContextClaims {
        principal: subject.clone(),
        agent_id: subject,
        tenant: policy.expected_tenant.clone(),
        audience: policy.expected_audience.clone(),
        policy_version: policy.expected_policy_version.clone(),
        roles,
        scopes,
        ..RequestContextClaims::default()
    };
    Ok(VerifiedRequestContext::from_verified_claims(
        claims, session,
    ))
}
