//! Explicit server owner for native development-lane operations.
//!
//! The six durable write methods are enumerated beside the two authority reads.
//! No classifier or wildcard commit arm may silently acquire a future Method.
//! Writes retain the single `PersistenceBackend::commit_development_lane`
//! authority and the graph-scoped mutation lock used by the prior route.

use std::sync::Arc;

use medulla_protocol_types::protocol::Method;
use medulla_protocol_types_result_contract::result_contract::coordination;
use medulla_protocol_types_result_contract::support_04::Response;
use medulla_protocol_types_result_contract::support_04::ResultPayload;
use medulla_server_api::api::persistence::PersistenceBackend;

/// Already-authorized graph and placement context for one development-lane op.
pub struct HandleContext<'a> {
    pub req_id: u64,
    pub graph_name: &'a str,
    /// The persistence id of the verified caller.
    pub caller: String,
    pub persistence: &'a Option<Arc<dyn PersistenceBackend>>,
    #[cfg(feature = "raft")]
    pub multi_raft: &'a Option<Arc<medulla_raft::raft::multi::MultiRaft>>,
    #[cfg(feature = "raft")]
    pub routed_raft: &'a Option<medulla_raft::raft::multi::RoutedRaftHandle>,
}

#[cfg(feature = "raft")]
// Err carries the protocol Response verbatim; boxing ripples through callers (precedent: medulla-h-compute).
#[allow(clippy::result_large_err)]
async fn enforce_leadership(ctx: &HandleContext<'_>) -> Result<(), Response> {
    let Some(routed) = ctx.routed_raft.as_ref() else {
        return Ok(());
    };
    let leader = routed.handle.current_leader().await;
    if leader != Some(routed.handle.node_id) {
        return Err(Response::stale_route(
            ctx.req_id,
            ctx.graph_name,
            routed.group_id,
            routed.epoch,
            leader,
            "development-lane operations require the current placement leader",
        ));
    }
    let Some(multi) = ctx.multi_raft.as_ref() else {
        return Ok(());
    };
    multi
        .read_barrier_group(routed.group_id)
        .await
        .map(|_barrier_index| ())
        .map_err(|error| {
            Response::err(
                ctx.req_id,
                format!("development-lane linearizability barrier failed: {error:?}"),
            )
        })
}

struct PreparedOperation {
    backend: Arc<dyn PersistenceBackend>,
    graph: String,
    now_ms: u64,
    _mutation_guard: medulla_server_api_knob_config::routed_write_coalescer::GraphLockGuard,
}

// Err carries the protocol Response verbatim; boxing ripples through callers (precedent: medulla-h-compute).
#[allow(clippy::result_large_err)]
async fn prepare(ctx: &HandleContext<'_>) -> Result<PreparedOperation, Response> {
    #[cfg(feature = "raft")]
    enforce_leadership(ctx).await?;
    let backend = ctx.persistence.as_ref().cloned().ok_or_else(|| {
        Response::err(
            ctx.req_id,
            "native development-lane persistence is unavailable",
        )
    })?;
    Ok(PreparedOperation {
        backend,
        graph: medulla_kernel::persist::sanitize(ctx.graph_name),
        now_ms: medulla_kernel::kernel::dispatch_support::authoritative_now_ms(),
        _mutation_guard: medulla_server_api_knob_config::routed_write_coalescer::lock_graph(
            ctx.graph_name,
        )
        .await,
    })
}

/// Handle the complete native development-lane surface.
// Err(Method) is the router's by-value fall-through; boxing allocates per unclaimed request (precedent: medulla-h-compute's router modules).
#[allow(clippy::result_large_err)]
pub async fn try_handle(ctx: HandleContext<'_>, method: Method) -> Result<Response, Method> {
    let response = match method {
        Method::QueryDevelopmentLane { request } => query(&ctx, &request).await,
        Method::DevelopmentLaneStatus { request } => status(&ctx, &request).await,
        method @ Method::ReserveDevelopmentLane { .. } => {
            let declared = ResultPayload::of_receipt::<coordination::ReserveDevelopmentLane>;
            commit(&ctx, method, declared).await
        }
        method @ Method::RenewDevelopmentLane { .. } => {
            let declared = ResultPayload::of_receipt::<coordination::RenewDevelopmentLane>;
            commit(&ctx, method, declared).await
        }
        method @ Method::ObserveDevelopmentLane { .. } => {
            let declared = ResultPayload::of_receipt::<coordination::ObserveDevelopmentLane>;
            commit(&ctx, method, declared).await
        }
        method @ Method::FinishDevelopmentLane { .. } => {
            let declared = ResultPayload::of_receipt::<coordination::FinishDevelopmentLane>;
            commit(&ctx, method, declared).await
        }
        method @ Method::CleanupDevelopmentLane { .. } => {
            let declared = ResultPayload::of_receipt::<coordination::CleanupDevelopmentLane>;
            commit(&ctx, method, declared).await
        }
        method @ Method::UpdateDevelopmentLaneQuota { .. } => {
            let declared = ResultPayload::of_receipt::<coordination::UpdateDevelopmentLaneQuota>;
            commit(&ctx, method, declared).await
        }
        other => return Err(other),
    };
    Ok(response)
}

/// Serve one authority read of a lane.
async fn query(
    ctx: &HandleContext<'_>,
    request: &medulla_result_types::epistemic_operations::DevelopmentLaneQueryRequest,
) -> Response {
    let operation = match prepare(ctx).await {
        Ok(operation) => operation,
        Err(response) => return response,
    };
    operation
        .backend
        .read_development_lane(&operation.graph, request, operation.now_ms)
        .await
        .map(|result| {
            Response::ok(
                ctx.req_id,
                ResultPayload::of::<coordination::QueryDevelopmentLane>(result),
            )
        })
        .unwrap_or_else(|error| {
            Response::err(
                ctx.req_id,
                format!("development-lane query failed: {error}"),
            )
        })
}

/// Serve one lane-status authority read.
async fn status(
    ctx: &HandleContext<'_>,
    request: &medulla_result_types::epistemic_operations::DevelopmentLaneStatusRequest,
) -> Response {
    let operation = match prepare(ctx).await {
        Ok(operation) => operation,
        Err(response) => return response,
    };
    operation
        .backend
        .read_development_lane_status(&operation.graph, request, operation.now_ms)
        .await
        .map(|result| {
            Response::ok(
                ctx.req_id,
                ResultPayload::of::<coordination::DevelopmentLaneStatus>(result),
            )
        })
        .unwrap_or_else(|error| {
            Response::err(
                ctx.req_id,
                format!("development-lane status read failed: {error}"),
            )
        })
}

/// Commit one development-lane write and serve its receipt as `declared`, the
/// result type the caller's own match arm names -- so the write surface has no
/// wildcard that could hand a future `Method` a lane receipt type.
async fn commit(
    ctx: &HandleContext<'_>,
    method: Method,
    declared: fn(&[u8]) -> Result<ResultPayload, String>,
) -> Response {
    let operation = match prepare(ctx).await {
        Ok(operation) => operation,
        Err(response) => return response,
    };
    operation
        .backend
        .commit_development_lane(&operation.graph, method, operation.now_ms, &ctx.caller)
        .await
        .map(|receipt| Response::ok(ctx.req_id, declared(&receipt)))
        .unwrap_or_else(|error| {
            Response::err(
                ctx.req_id,
                format!("development-lane commit failed: {error}"),
            )
        })
}
