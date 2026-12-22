//! Served harness session index write (MEDULLA-ORCH-VOCAB-R009.101.1).
//!
//! `IndexHarnessSessionBatch` is gateway-routed (`Route::IndexHarnessSessionBatch`). The batch
//! is admitted against the tenant's graph by `medulla_h_ingest::harness_session::admit_batch`
//! (every record verified before anything is planned) and the planned index nodes, receipt
//! node, counter node and `indexesRun` edges commit as the one `BatchUpdate` through the staged
//! gateway. The admission reads the counter revision and the batch commits under one hold of the
//! graph's write lane, so two racing batches never both write index revision `n + 1`. An identical replay plans no write and answers from the
//! plan.

use super::process_compile::batch;
use super::*;
use medulla_h_ingest_repository::harness_session::admit_batch;
use medulla_protocol_types_result_contract::result_contract::coordination::IndexHarnessSessionBatch;
use medulla_server_api_knob_config::knob_config::knobs;

/// The `Route::IndexHarnessSessionBatch` entry.
pub async fn handle_index_harness_session_batch(
    ctx: &MutationCtx<'_>,
    _tenant_id: &str,
    method: &Method,
) -> Option<Response> {
    let Method::IndexHarnessSessionBatch { batch: request } = method else {
        return None;
    };
    let limit =
        usize::try_from(knobs().orchestration_limits_session_batch_max).unwrap_or(usize::MAX);
    // The admission reads the index revision and the commit writes the next one under one
    // hold of the graph's write lane, so two racing batches never both write revision n + 1.
    // A check inside the commit closure would come too late: a row-local `BatchUpdate` is
    // durable before its closure runs.
    let lane =
        medulla_server_api_knob_config::routed_write_coalescer::lock_graph(ctx.graph_name).await;
    let admission = match admit_batch(ctx.core, ctx.tenant_scope, request, limit) {
        Ok(admission) => admission,
        Err(error) => return Some(Response::err(ctx.req_id, error)),
    };
    if admission.operations.is_empty() {
        return Some(
            match ResultPayload::of::<IndexHarnessSessionBatch>(admission.result) {
                Ok(payload) => Response::ok(ctx.req_id, payload),
                Err(error) => Response::err(ctx.req_id, error),
            },
        );
    }
    let write = match batch(&admission.operations) {
        Ok(write) => write,
        Err(error) => return Some(Response::err(ctx.req_id, error)),
    };
    let Method::BatchUpdate { operations_msgpack } = &write else {
        unreachable!("an admitted batch is a BatchUpdate");
    };
    let operations = operations_msgpack.clone();
    let result = admission.result;
    let plan = MutationPlan::for_method(&write);
    Some(
        medulla_server_ops::api::ingest::graph::commit_gateway_under_lane(
            ctx,
            &lane,
            &plan,
            &write,
            move |core| {
                medulla_graph_algos::algorithms::batch_update(core, &operations)
                    .and_then(|_| ResultPayload::of::<IndexHarnessSessionBatch>(result))
            },
        )
        .await,
    )
}
