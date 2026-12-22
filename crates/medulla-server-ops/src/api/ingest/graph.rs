//! Graph-handler commit gateway shared by crates below `medulla-h-graph`.

use medulla_graph_core::graph::GraphCore;
use medulla_protocol_types::protocol::Method;
use medulla_protocol_types_result_contract::support_04::Response;
use medulla_protocol_types_result_contract::support_04::ResultPayload;
use medulla_server_mutation::mutation;
use medulla_server_mutation::mutation::MutationCtx;
use medulla_server_mutation::mutation::MutationPlan;

/// Keep the mutation kernel behind a heap indirection so this module's large
/// gateway match does not embed one copy of the kernel future in every arm.
/// Without this boundary the generated `try_handle_gateway` future exceeds
/// Tokio's default worker-thread stack on ordinary mutation requests.
pub async fn commit_gateway<F>(
    ctx: &MutationCtx<'_>,
    plan: &MutationPlan,
    method: &Method,
    apply: F,
) -> Response
where
    F: FnOnce(&GraphCore) -> Result<ResultPayload, String>,
{
    Box::pin(mutation::commit_mutation(ctx, plan, method, apply)).await
}

/// [`commit_gateway`] for a caller that admitted the write under `lane`, the graph's write
/// lane it still holds.
pub async fn commit_gateway_under_lane<F>(
    ctx: &MutationCtx<'_>,
    lane: &medulla_server_api_knob_config::routed_write_coalescer::GraphLockGuard,
    plan: &MutationPlan,
    method: &Method,
    apply: F,
) -> Response
where
    F: FnOnce(&GraphCore) -> Result<ResultPayload, String>,
{
    Box::pin(mutation::commit_mutation_under_lane(
        ctx, lane, plan, method, apply,
    ))
    .await
}

/// Serve a read-only graph-schema operation from the live graph, never through
/// the write lane (MEDULLA-TYPED-PACKS-R051.1).
///
/// A read neither stages an image of the graph nor holds `lock_graph`: `apply`
/// borrows the resident core, which publishes only whole committed versions, so
/// a concurrent writer is neither blocked by the read nor observed half-done.
pub fn read_gateway<F>(req_id: u64, core: &GraphCore, apply: F) -> Response
where
    F: FnOnce(&GraphCore) -> Result<ResultPayload, String>,
{
    match apply(core) {
        Ok(payload) => Response::ok(req_id, payload),
        Err(error) => Response::err(req_id, error),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A read answers while another request holds the graph's write lane.
    #[tokio::test]
    async fn a_read_gateway_call_does_not_wait_for_the_graph_write_lock() {
        let core = GraphCore::new();
        let _writer =
            medulla_server_api_knob_config::routed_write_coalescer::lock_graph("read-gateway-g")
                .await;
        let answered = read_gateway(1, &core, |_| Ok(ResultPayload::Bool(true)));
        assert!(answered.error.is_none(), "{:?}", answered.error);
        assert!(answered.result.is_some());
    }
}
