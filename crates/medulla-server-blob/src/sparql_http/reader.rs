//! Who reads over HTTP, and what of a graph it reads (MEDULLA-FEDERATED-QUERY-R740.7).

use std::sync::Arc;

use medulla_graph_core::graph::GraphCore;
use medulla_isolation::isolation::{AccessLevel, IsolationLayer};
use medulla_protocol_types_result_contract::support_04::GraphType;
use medulla_server_api::state::ServerState;
use medulla_server_api_knob_config::authority_context::VerifiedRequestContext;
use medulla_server_api_knob_config::carrier::GraphReadAuthority;
use medulla_server_api_knob_config::server_context::ServerContext;
use medulla_server_auth::access::check_graph_access;
use medulla_server_auth::auth::BearerCredential;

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
                let context = VerifiedRequestContext::authenticated_token_subject(server, &claims)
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

    /// Whether the reader may read the graph `name`. A graph it may not read answers as one that
    /// does not exist. Asks the catalog, so no graph is opened for the answer.
    pub(super) fn may_read(&self, state: &ServerState, name: &str) -> bool {
        self.shared_token
            || state.registry.catalog_record(name).is_some_and(|graph| {
                self.may_open(
                    &state.isolation,
                    name,
                    graph.graph_type,
                    graph.owner.as_deref(),
                    graph.importing.as_deref(),
                )
            })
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
        importing: Option<&str>,
    ) -> bool {
        self.shared_token
            || check_graph_access(
                isolation,
                Some(self.context.agent_id()),
                name,
                graph_type,
                owner,
                importing,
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
