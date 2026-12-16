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
