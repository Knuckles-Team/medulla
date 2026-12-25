//! The connector-pack operations that change what a connector MAY publish:
//! binding an importer, removing that binding, and permanent retirement
//! (PB3, ruling D7).
//!
//! All three run under `admin:connector-pack`, which the request boundary
//! gates behind the RBAC admin capability (never bare `kg:admin`), and asks for
//! that capability again under its lock. A retirement takes the tenant's pack
//! lock alone, a binding change the lock of its connector, so none of them
//! interleaves with an import of that connector between its planning snapshot
//! and its catalog commit.

use std::sync::Arc;

use tokio::sync::RwLock;

#[cfg(feature = "redb")]
use medulla_persistence_catalog_ledgers::connector_pack::admin as binding;
#[cfg(feature = "redb")]
use medulla_persistence_catalog_ledgers::connector_pack::admin::ConnectorPackAdminExt;
#[cfg(feature = "redb")]
use medulla_persistence_records::agent_library::AgentLibraryStore;
use medulla_protocol_types_result_contract::support_04::Response;
use medulla_server_api::state::ServerState;
use medulla_server_api_knob_config::authority_context::VerifiedRequestContext;

/// One served admin entry point: the dispatch signature, the named refusal in
/// a build without the Agent Library, and the redb body `$body`.
macro_rules! connector_pack_admin_entry {
    ($(#[$meta:meta])* $name:ident($request:ty) => $body:ident) => {
        $(#[$meta])*
        pub(crate) async fn $name(
            state: &Arc<RwLock<ServerState>>,
            req_id: u64,
            verified: &VerifiedRequestContext,
            request: $request,
        ) -> Response {
            #[cfg(not(feature = "redb"))]
            {
                let _ = (state, verified, request);
                Response::err(req_id, REQUIRES_REDB)
            }
            #[cfg(feature = "redb")]
            {
                $body(state, req_id, verified, request).await
            }
        }
    };
}

connector_pack_admin_entry! {
    /// Bind a connector to the importer allowed to publish its packs.
    serve_bind(medulla_catalog_types::connector_pack::ConnectorPackBindRequest) => bind
}

connector_pack_admin_entry! {
    /// Remove a connector's importer binding; the configured bootstrap importer
    /// applies to it again.
    serve_unbind(medulla_catalog_types::connector_pack::ConnectorPackUnbindRequest) => unbind
}

connector_pack_admin_entry! {
    /// Permanently retire named entries. Unlike withdrawal this cannot be undone
    /// by a later import: a retired entry that reappears is
    /// `RETIRED_ENTRY_RETURNED`.
    serve_retire(medulla_catalog_types::connector_pack::ConnectorPackRetireRequest) => retire
}

#[cfg(feature = "redb")]
async fn bind(
    state: &Arc<RwLock<ServerState>>,
    req_id: u64,
    verified: &VerifiedRequestContext,
    request: medulla_catalog_types::connector_pack::ConnectorPackBindRequest,
) -> Response {
    let medulla_catalog_types::connector_pack::ConnectorPackBindRequest {
        context,
        connector,
        importer,
    } = request;
    admin_write::<medulla_protocol_types::result_contract::storage::ConnectorPackBind, _>(
        AdminWrite {
            state,
            req_id,
            verified,
            context,
            purpose: "connector-pack:bind",
            lock: PackLock::Connector(connector.clone()),
        },
        move |store, context| {
            store.change_connector_pack_binding(
                context,
                &connector,
                binding::BindingChange::Bind {
                    importer: &importer,
                },
            )
        },
    )
    .await
}

#[cfg(feature = "redb")]
async fn unbind(
    state: &Arc<RwLock<ServerState>>,
    req_id: u64,
    verified: &VerifiedRequestContext,
    request: medulla_catalog_types::connector_pack::ConnectorPackUnbindRequest,
) -> Response {
    let medulla_catalog_types::connector_pack::ConnectorPackUnbindRequest { context, connector } =
        request;
    admin_write::<medulla_protocol_types::result_contract::storage::ConnectorPackUnbind, _>(
        AdminWrite {
            state,
            req_id,
            verified,
            context,
            purpose: "connector-pack:unbind",
            lock: PackLock::Connector(connector.clone()),
        },
        move |store, context| {
            store.change_connector_pack_binding(context, &connector, binding::BindingChange::Unbind)
        },
    )
    .await
}

#[cfg(feature = "redb")]
async fn retire(
    state: &Arc<RwLock<ServerState>>,
    req_id: u64,
    verified: &VerifiedRequestContext,
    request: medulla_catalog_types::connector_pack::ConnectorPackRetireRequest,
) -> Response {
    let medulla_catalog_types::connector_pack::ConnectorPackRetireRequest {
        context,
        connector,
        uri_pages,
    } = request;
    let names_agents = verified.allows_method("agent:library-read", false);
    admin_write::<medulla_protocol_types::result_contract::storage::ConnectorPackRetire, _>(
        AdminWrite {
            state,
            req_id,
            verified,
            context,
            purpose: "connector-pack:retire",
            lock: PackLock::Tenant,
        },
        move |store, context| {
            medulla_catalog_types::connector_pack::verify_pages(&uri_pages)
                .map_err(|detail| format!("MALFORMED_INDEX: {detail}"))?;
            let uris: Vec<String> =
                medulla_catalog_types::connector_pack::flatten_pages(&uri_pages)
                    .cloned()
                    .collect();
            let tenant = context.tenant_id.clone();
            let mut retired =
                store.retire_connector_pack_entries(context, &connector, uris.as_slice())?;
            if names_agents {
                name_agents(&mut retired, |retired| {
                    framed_agents(store, &tenant, retired)
                });
            }
            Ok(retired)
        },
    )
    .await
}

/// Put the agents of `list` into the answer. The entries are retired by now, so a list that fails
/// is said in the answer and never turns it into an error.
#[cfg(feature = "redb")]
fn name_agents(
    retired: &mut medulla_catalog_types::connector_pack::PackRetireResult,
    list: impl FnOnce(
        &medulla_catalog_types::connector_pack::PackRetireResult,
    ) -> Result<medulla_catalog_types::connector_pack::PackRetiredAgents, String>,
) {
    match list(retired) {
        Ok(agents) => retired.agents = Some(agents),
        Err(error) => {
            tracing::warn!(
                code = "PACK_RETIRED_AGENTS_UNLISTED",
                batch_id = %retired.batch_id,
                %error,
                "a connector pack entry is retired and the agents it framed could not be listed"
            );
            retired.agents_unlisted = true;
        }
    }
}

/// The agents whose system prompt is among what was retired.
#[cfg(feature = "redb")]
fn framed_agents(
    store: &AgentLibraryStore,
    tenant: &str,
    retired: &medulla_catalog_types::connector_pack::PackRetireResult,
) -> Result<medulla_catalog_types::connector_pack::PackRetiredAgents, String> {
    use medulla_agent_types::agent_component::AgentComponentKind;
    use medulla_catalog_types::connector_pack::{PackRetiredAgent, PackRetiredAgents};
    let prompts: std::collections::BTreeSet<&str> =
        medulla_catalog_types::connector_pack::flatten_pages(&retired.retired_pages)
            .filter(|pin| pin.kind == AgentComponentKind::McpPrompt)
            .map(|pin| pin.component_id.as_str())
            .collect();
    if prompts.is_empty() {
        return Ok(PackRetiredAgents {
            count: 0,
            first: Vec::new(),
        });
    }
    let framed = store.agents_framed_by(tenant, &prompts)?;
    let first = framed.first.into_iter();
    Ok(PackRetiredAgents {
        count: framed.count,
        first: first
            .map(|(agent_id, entry_revision)| PackRetiredAgent {
                agent_id,
                entry_revision,
            })
            .collect(),
    })
}

#[cfg(not(feature = "redb"))]
const REQUIRES_REDB: &str = "ConnectorPack admin requires the redb feature";

/// The request-side inputs every administrative write binds.
#[cfg(feature = "redb")]
struct AdminWrite<'a> {
    state: &'a Arc<RwLock<ServerState>>,
    req_id: u64,
    verified: &'a VerifiedRequestContext,
    context: medulla_agent_types::agent_library::AgentLibraryMutationContext,
    purpose: &'static str,
    lock: PackLock,
}

/// What a write must not run beside.
#[cfg(feature = "redb")]
enum PackLock {
    /// Every other pack write of the tenant.
    Tenant,
    /// The writes of this connector, and those that hold the tenant alone
    /// (MEDULLA-TYPED-PACKS-R106.25).
    Connector(medulla_types_contract::contract::ResourceId),
}

/// Bind the verified context, take the lock of the write, and run `write`
/// on the blocking pool, answering with `M`'s declared result.
#[cfg(feature = "redb")]
async fn admin_write<M, F>(request: AdminWrite<'_>, write: F) -> Response
where
    M: medulla_protocol_types_result_contract::result_contract::MethodResult,
    M::Encoding: medulla_protocol_types_result_contract::result_contract::EncodeRef<M::Body>,
    M::Body: Send + 'static,
    F: FnOnce(
            &AgentLibraryStore,
            medulla_agent_types::agent_library::AgentLibraryMutationContext,
        ) -> Result<M::Body, String>
        + Send
        + 'static,
{
    let req_id = request.req_id;
    match run_admin_write::<M, F>(request, write).await {
        Ok(body) => Response::ok(
            req_id,
            medulla_protocol_types_result_contract::support_04::ResultPayload::of_ref::<M>(&body),
        ),
        Err(error) => Response::err(req_id, error),
    }
}

#[cfg(feature = "redb")]
async fn run_admin_write<M, F>(request: AdminWrite<'_>, write: F) -> Result<M::Body, String>
where
    M: medulla_protocol_types_result_contract::result_contract::MethodResult,
    M::Body: Send + 'static,
    F: FnOnce(
            &AgentLibraryStore,
            medulla_agent_types::agent_library::AgentLibraryMutationContext,
        ) -> Result<M::Body, String>
        + Send
        + 'static,
{
    let tenant = request.verified.tenant();
    let guard: Box<dyn Send> = match &request.lock {
        PackLock::Tenant => Box::new(super::tenant_pack_lock(tenant).await?),
        PackLock::Connector(name) => {
            Box::new(super::import_lock(tenant, [name.as_str(), name.as_str()]).await?)
        }
    };
    // The right was asked for before the wait, and it may have been taken meanwhile.
    {
        let state = request.state.read().await;
        if !state.local_anonymous {
            medulla_server_auth::access::require_admin_capability(
                &state.isolation,
                Some(request.verified.agent_id()),
                "admin:connector-pack",
            )?;
        }
    }
    let store = super::agent_library_store(request.state).await?;
    let context = medulla_persistence_records::agent_library::context::bind_agent_library_context(
        &store,
        request.req_id,
        request.verified,
        request.context,
        request.purpose,
        true,
    )?;
    // The blocking write owns the lock: a dropped dispatch future cannot free
    // the tenant while the write still runs (EH-536).
    medulla_server_api::api::dispatch_support::blocking_task("connector pack admin", move || {
        let _held = guard;
        write(&store, context)
    })
    .await
}

#[cfg(all(test, feature = "redb"))]
mod tests {
    use super::*;
    use medulla_catalog_types::connector_pack::{PackRetireResult, PackRetiredAgents};

    /// What is retired stays an answer when the agents can not be listed, and the answer says so.
    // spec: MEDULLA-TYPED-PACKS-R106.14
    #[test]
    fn a_retirement_whose_agents_can_not_be_listed_is_still_one() {
        let retired = || PackRetireResult {
            schema_version: 1,
            tenant_id: "t".into(),
            connector: medulla_types_contract::contract::ResourceId::new("demo").unwrap(),
            retired_pages: Vec::new(),
            batch_id: "b".into(),
            committed_version: 1,
            agents: None,
            agents_unlisted: false,
        };
        let mut failed = retired();
        name_agents(&mut failed, |_| Err("a torn row".to_string()));
        assert!(failed.agents.is_none() && failed.agents_unlisted);
        assert!(!serde_json::to_string(&failed).unwrap().contains("torn"));
        let mut listed = retired();
        let none = PackRetiredAgents {
            count: 0,
            first: Vec::new(),
        };
        name_agents(&mut listed, |_| Ok(none.clone()));
        assert_eq!((listed.agents, listed.agents_unlisted), (Some(none), false));
    }
}
