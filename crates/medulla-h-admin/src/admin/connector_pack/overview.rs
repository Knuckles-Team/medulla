//! Served overview of the packs of a tenant (MEDULLA-TYPED-PACKS-R106.11).

use std::sync::Arc;

use tokio::sync::RwLock;

use medulla_catalog_types::connector_pack::overview::ConnectorPackOverviewRequest;
use medulla_protocol_types_result_contract::support_04::Response;
use medulla_server_api::state::ServerState;
use medulla_server_api_knob_config::authority_context::VerifiedRequestContext;

#[cfg(not(feature = "redb"))]
pub(crate) async fn serve(
    _state: &Arc<RwLock<ServerState>>,
    req_id: u64,
    _verified: &VerifiedRequestContext,
    _request: ConnectorPackOverviewRequest,
) -> Response {
    Response::err(req_id, "ConnectorPack.overview requires the redb feature")
}

/// One page of what the engine holds of the connectors of the caller's tenant.
#[cfg(feature = "redb")]
pub(crate) async fn serve(
    state: &Arc<RwLock<ServerState>>,
    req_id: u64,
    verified: &VerifiedRequestContext,
    request: ConnectorPackOverviewRequest,
) -> Response {
    use medulla_persistence_catalog_ledgers::connector_pack::{
        overview::overview, pack_tenant_key,
    };
    use medulla_protocol_types::result_contract::storage::ConnectorPackOverview;
    use medulla_protocol_types_result_contract::support_04::ResultPayload;

    if request.tenant_id != pack_tenant_key(verified) {
        return Response::err(
            req_id,
            "ACCESS_DENIED: connector pack tenant must match verified request tenant",
        );
    }
    let store = match super::agent_library_store(state).await {
        Ok(store) => store,
        Err(error) => return Response::err(req_id, error),
    };
    let bootstrap = state.read().await.connector_pack_importers.clone();
    let page = medulla_server_api::api::dispatch_support::blocking_task(
        "connector pack overview",
        move || overview(&store, &request, bootstrap.as_deref()),
    )
    .await;
    match page {
        Ok(page) => Response::ok(
            req_id,
            ResultPayload::of_ref::<ConnectorPackOverview>(&page),
        ),
        Err(error) => Response::err(req_id, error),
    }
}
