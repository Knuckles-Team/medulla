//! Served statements of a host about the packs of its tenant (MEDULLA-TYPED-PACKS-R106.10).
//!
//! The engine derives the catalog of a connector from the pack it holds. This door takes what
//! the pack cannot know, and only from a caller that may write the graph of the catalog.

use std::sync::Arc;

use tokio::sync::RwLock;

use medulla_catalog_types::connector_pack::describe::ConnectorPackDescribeRequest;
use medulla_protocol_types_result_contract::support_04::Response;
use medulla_server_api::state::ServerState;
use medulla_server_api_knob_config::authority_context::VerifiedRequestContext;

#[cfg(not(feature = "redb"))]
pub(crate) async fn serve(
    _state: &Arc<RwLock<ServerState>>,
    req_id: u64,
    _verified: &VerifiedRequestContext,
    _request: ConnectorPackDescribeRequest,
) -> Response {
    Response::err(req_id, "ConnectorPack.describe requires the redb feature")
}

/// Accept or refuse each statement of the request.
#[cfg(feature = "redb")]
pub(crate) async fn serve(
    state: &Arc<RwLock<ServerState>>,
    req_id: u64,
    verified: &VerifiedRequestContext,
    request: ConnectorPackDescribeRequest,
) -> Response {
    use medulla_protocol_types::result_contract::storage::ConnectorPackDescribe;
    use medulla_protocol_types_result_contract::support_04::ResultPayload;

    match describe(state, req_id, verified, request).await {
        Ok(result) => Response::ok(
            req_id,
            ResultPayload::of_ref::<ConnectorPackDescribe>(&result),
        ),
        Err(error) => Response::err(req_id, error),
    }
}

#[cfg(feature = "redb")]
async fn describe(
    state: &Arc<RwLock<ServerState>>,
    req_id: u64,
    verified: &VerifiedRequestContext,
    request: ConnectorPackDescribeRequest,
) -> Result<medulla_catalog_types::connector_pack::describe::ConnectorPackDescribeResult, String> {
    use medulla_persistence_catalog_ledgers::connector_pack::describe::ConnectorPackDescribeExt;

    // The right to write the graph is judged before anything is said about a pack.
    medulla_server_auth::access::open_named_graph(
        state,
        Some(verified.agent_id()),
        &request.graph,
        medulla_isolation::isolation::AccessLevel::Write,
    )
    .await?;
    let store = super::agent_library_store(state).await?;
    let bootstrap = state.read().await.connector_pack_importers.clone();
    let context = medulla_persistence_records::agent_library::context::bind_agent_library_context(
        &store,
        req_id,
        verified,
        request.context,
        "connector-pack:describe",
        true,
    )?;
    let (stated_by, graph) = (verified.agent_id().to_string(), request.graph);
    let statements = request.statements;
    // No pack lock: the commit compares each head again, so a pack that is replaced meanwhile
    // refuses its own statement and nothing waits for the imports of other connectors.
    medulla_server_api::api::dispatch_support::blocking_task("connector pack describe", move || {
        let tenant = context.tenant_id.clone();
        let approved = |connector: &medulla_types_contract::contract::ResourceId| {
            medulla_persistence_catalog_ledgers::connector_pack::importer::require_importer(
                &store,
                &tenant,
                connector,
                bootstrap.as_deref(),
            )
        };
        store.describe_connector_packs(context, &stated_by, &graph, &statements, &approved)
    })
    .await
}
