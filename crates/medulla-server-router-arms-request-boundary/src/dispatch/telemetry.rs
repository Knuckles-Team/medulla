//! `Method::TelemetryDerive` (EH-408 / EH-409): stored telemetry becomes
//! ontology-bound facts in the request graph.
//!
//! One served derivation, end to end:
//!
//! 1. [`collect`] reads the caller's telemetry from the in-process
//!    observability store (`ServerState::obs`) over `[from_ms, to_ms)`:
//!    log records from the named streams, each of which must lie in the
//!    caller's tenant namespace (`<tenant>` or `<tenant>/…`; any other stream
//!    refuses the whole request), plus the spans and metric samples that carry
//!    the caller's tenant under [`collect::TENANT_ATTRIBUTE`]. Telemetry with
//!    no tenant marker belongs to no caller and is never read.
//! 2. [`declarations`] reads the request graph's individuals whose class the
//!    ontology subsumes under Server / Service / Host / Workload / Agent
//!    ([`classes`]) through the verified caller's row-level read authority:
//!    their declared resolution keys and declared health.
//! 3. The pure engine (`medulla_stream::telemetry`) binds, rolls up, runs the
//!    declared CEP patterns and checks conformance.
//! 4. [`materialize`] turns every fact into one upsert of a `BatchUpdate`
//!    that is dispatched through the ordinary graph gateway
//!    (`dispatch_graph_op`) under the same verified context -- so the write
//!    is ACL-checked, durable, audited and CDC-emitted like any other graph
//!    write, and a re-derivation of the same telemetry is an idempotent upsert
//!    of the same fact ids.

mod classes;
mod collect;
mod declarations;
mod materialize;
#[cfg(test)]
mod tests;

#[cfg(feature = "obs")]
use medulla_server_obs::obs::ObsStateExt;
use std::sync::Arc;

use medulla_protocol_types_result_contract::result_contract::ingestion::TelemetryDerive as TelemetryDeriveResult;
use medulla_query_types::telemetry_derive::TelemetryDeriveReceipt;
use medulla_stream::telemetry::{derive_facts, fact_graph, TelemetryFacts, TelemetryPolicy};
use tokio::sync::RwLock;

use medulla_protocol_types::protocol::Method;
use medulla_protocol_types_result_contract::support_04::Response;
use medulla_server_api::state::ServerState;
use medulla_server_api_knob_config::authority_context::VerifiedRequestContext;
use medulla_server_graph::dispatch::graph_pipeline::dispatch_graph_op;
use medulla_server_graph_request_boundary::dispatch::shared::timed_read;
use medulla_server_obs::obs::ObsState;

use collect::Window;
use materialize::{FactBatch, FactOwner};

/// Bounds on the MessagePack policy a caller sends.
const MAX_POLICY_BYTES: usize = 256 * 1024;
const MAX_POLICY_ITEMS: usize = 16_384;
const MAX_POLICY_DEPTH: usize = 32;

/// The fields of one `Method::TelemetryDerive`.
pub struct DeriveRequest {
    pub from_ms: u64,
    pub to_ms: u64,
    pub streams: Vec<String>,
    pub policy_msgpack: Vec<u8>,
}

/// Who asked, and which graph the facts are written into.
pub struct DeriveTarget<'a> {
    pub graph: &'a str,
    pub req_id: u64,
    pub caller: Option<&'a str>,
    pub verified: &'a VerifiedRequestContext,
}

/// Serve one derivation.
pub async fn handle_telemetry_derive(
    state: &Arc<RwLock<ServerState>>,
    target: DeriveTarget<'_>,
    request: DeriveRequest,
) -> Response {
    let req_id = target.req_id;
    medulla_server_graph_request_boundary::dispatch::shared::typed_response::<TelemetryDeriveResult>(
        req_id,
        derive(state, &target, request).await,
    )
}

async fn derive(
    state: &Arc<RwLock<ServerState>>,
    target: &DeriveTarget<'_>,
    request: DeriveRequest,
) -> Result<TelemetryDeriveReceipt, String> {
    let policy = decode_policy(&request.policy_msgpack)?;
    let window = Window::new(request.from_ms, request.to_ms)?;
    let tenant = target.verified.tenant().to_string();
    collect::require_tenant_streams(&tenant, &request.streams)?;
    let obs = observability_store(state).await?;
    let streams = request.streams;
    let signals = medulla_kernel::kernel::dispatch_support::spawn_blocking(move || {
        collect::tenant_signals(&obs, &tenant, &window, &streams)
    })
    .await
    .map_err(|_| "telemetry read worker failed".to_string())??;
    let declared = declarations::read(state, target.graph, target.verified).await?;
    let facts = derive_facts(&policy, &declared.declarations, &signals);
    let graph = fact_graph(&facts).map_err(|_| "telemetry fact encoding failed".to_string())?;
    let owner = FactOwner {
        tenant_id: target.verified.tenant(),
        agent_id: target.verified.agent_id(),
    };
    let batch = materialize::fact_batch(&graph, &owner)?;
    write_facts(state, target, &batch).await?;
    Ok(receipt(signals.len(), declared.invalid, &facts, batch))
}

fn decode_policy(policy_msgpack: &[u8]) -> Result<TelemetryPolicy, String> {
    let limits = medulla_types::msgpack::MsgpackLimits::new(
        MAX_POLICY_BYTES,
        MAX_POLICY_ITEMS,
        MAX_POLICY_DEPTH,
    );
    medulla_types::msgpack::decode_bounded(policy_msgpack, limits).map_err(|_| {
        "INVALID_ARGUMENT: policy_msgpack is not a bounded TelemetryPolicy".to_string()
    })
}

/// The in-process observability store, or a typed refusal when this engine
/// was started without one.
async fn observability_store(state: &Arc<RwLock<ServerState>>) -> Result<Arc<ObsState>, String> {
    timed_read(state).await.obs().ok_or_else(|| {
        "TELEMETRY_UNAVAILABLE: this engine has no observability store configured".to_string()
    })
}

/// Commit the batch as ONE graph operation (the gateway's replay protection
/// is keyed by the request, so a derivation never issues a second write).
async fn write_facts(
    state: &Arc<RwLock<ServerState>>,
    target: &DeriveTarget<'_>,
    batch: &FactBatch,
) -> Result<(), String> {
    if batch.is_empty() {
        return Ok(());
    }
    let method = Method::BatchUpdate {
        operations_msgpack: batch.operations_msgpack.clone(),
    };
    let response = dispatch_graph_op(
        state,
        target.graph,
        target.req_id,
        target.caller,
        target.verified,
        method,
    )
    .await;
    match response.refusal_text() {
        Some(refusal) => Err(refusal),
        None => Ok(()),
    }
}

fn receipt(
    signals_read: usize,
    invalid_declarations: usize,
    facts: &TelemetryFacts,
    batch: FactBatch,
) -> TelemetryDeriveReceipt {
    let count = |n: usize| n as u64;
    TelemetryDeriveReceipt {
        signals_read: count(signals_read),
        observations: count(facts.observations.len()),
        anomalies: count(facts.anomalies.len()),
        incidents: count(facts.incidents.len()),
        violations: count(facts.violations.len()),
        unresolved: count(facts.unresolved.len()),
        ignored_metric_samples: facts.ignored_metric_samples,
        invalid_declarations: count(invalid_declarations),
        nodes_written: count(batch.fact_ids.len()),
        edges_written: count(batch.edges),
        fact_ids: batch.fact_ids,
    }
}
