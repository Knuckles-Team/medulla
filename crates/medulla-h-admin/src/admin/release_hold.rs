//! `ReleaseHold`: the end of the hold of an engine on a restored store
//! (`MEDULLA-DURABLE-KERNEL-R862.21`).

use std::sync::Arc;

use medulla_direct_state::hold::{EngineHold, LeftOut, Release};
use medulla_mutation_types::mutation_scope::DurabilityDomain;
use medulla_persistence::redb_backend::{AdminAudit, RedbBackend};
use medulla_protocol_types::result_contract::storage::ReleaseHold;
use medulla_protocol_types_result_contract::storage_wire::{HeldOutbox, HoldReport};
use medulla_protocol_types_result_contract::support_04::{Response, ResultPayload};
use medulla_server_api::api::persistence::PersistenceBackend as _;
use medulla_server_api::state::ServerState;
use medulla_server_ops::api::admin::saga::{
    current_admin_saga_authority, finish_admin_saga, AdminSaga,
};
use medulla_transaction::{OutboxView, OutboxViewAnswer};
use medulla_types_contract::contract::ServerErrorCode;
use tokio::sync::RwLock;

use super::cluster::{AdminSagaCall, PassedSchedules};

fn now_ms() -> u64 {
    medulla_kernel::kernel::dispatch_support::authoritative_now_ms()
}

/// The outbox rows that wait in every graph, by the consumer they wait for.
async fn waiting_rows(
    state: &Arc<RwLock<ServerState>>,
    backend: &RedbBackend,
) -> Result<Vec<HeldOutbox>, String> {
    let mut graphs: Vec<String> = state
        .read()
        .await
        .registry
        .list()
        .into_iter()
        .map(|(graph, _)| graph)
        .collect();
    graphs.sort();
    let now = now_ms();
    let mut waiting = Vec::new();
    for graph in graphs {
        let stored = medulla_kernel::persist::sanitize(&graph);
        let answer = backend
            .read_mutation_outbox_view(&stored, OutboxView::Consumers)
            .await?;
        let OutboxViewAnswer::Consumers(consumers) = answer else {
            return Err("INTERNAL: the outbox answered another view".to_string());
        };
        for consumer in consumers {
            let Some(topic) = consumer.topic.filter(|_| consumer.pending > 0) else {
                continue;
            };
            waiting.push(HeldOutbox {
                graph: graph.clone(),
                consumer: consumer.consumer,
                topic,
                rows: consumer.pending,
                at_least: consumer.pending_is_lower_bound,
                oldest_ms: now.saturating_sub(consumer.oldest_pending_age_ms),
            });
        }
    }
    Ok(waiting)
}

/// Answer what waits for the release and, with `execute`, release the engine.
pub(super) async fn handle(
    state: &Arc<RwLock<ServerState>>,
    call: AdminSagaCall<'_>,
    (schedules_due, schedules_oldest_ms): PassedSchedules,
    execute: bool,
    drop_before_ms: Option<u64>,
) -> Response {
    if drop_before_ms.is_some_and(|time| time > now_ms()) {
        return Response::err(
            call.req_id,
            "INVALID_ARGUMENT: drop_before_ms lies in the future and would drop new events",
        );
    }
    let hold = state.read().await.hold.clone();
    let held = hold.held();
    let outbox = match waiting_rows(state, call.backend).await {
        Ok(outbox) if held.is_some() => outbox,
        Ok(_) => Vec::new(),
        Err(error) => return Response::err(call.req_id, error),
    };
    let object_root_moved = match held.is_some() {
        true => call.backend.object_root_moved(execute).await,
        false => Ok(Vec::new()),
    };
    let object_root_moved = match object_root_moved {
        Ok(moved) => moved,
        Err(error) => return Response::err(call.req_id, error),
    };
    let report = HoldReport {
        held: held.is_some(),
        released: false,
        since_ms: held.as_ref().map(|record| record.since_ms),
        reason: held.as_ref().map(|record| record.reason().to_string()),
        rights_from_ms: held.as_ref().and_then(|record| record.content_from_ms),
        object_root_moved,
        schedules_due: held.as_ref().map_or(0, |_| schedules_due),
        schedules_oldest_ms: schedules_oldest_ms.filter(|_| held.is_some()),
        outbox,
        drop_before_required: held
            .as_ref()
            .is_some_and(|record| record.left_out == LeftOut::Unknown),
        drop_before_ms,
    };
    if execute {
        return execute_release(state, call, &hold, report).await;
    }
    answer(call.req_id, ResultPayload::of::<ReleaseHold>(report))
}

/// Release the engine, or answer the result of the same request when it released it before.
async fn execute_release(
    state: &Arc<RwLock<ServerState>>,
    call: AdminSagaCall<'_>,
    hold: &EngineHold,
    report: HoldReport,
) -> Response {
    let authority = match current_admin_saga_authority() {
        Ok(authority) => authority,
        Err(error) => return Response::err(call.req_id, error),
    };
    let request = authority.namespace("release-hold", authority.idempotency_key());
    if !hold.was_released_by(&request) {
        if let Err(refused) = hold.check_release(report.drop_before_ms) {
            return Response::err(call.req_id, refused.to_string());
        }
        if let Some(first) = report.object_root_moved.first() {
            return Response::err(
                call.req_id,
                format!(
                    "{}: {first} ({} graphs in all). The engine that this store was copied from \
                     still runs or ran on. Start with an empty data directory to take the content \
                     of the object root, or configure another object root to keep the content of \
                     this store",
                    ServerErrorCode::ObjectPublishStale.as_str(),
                    report.object_root_moved.len()
                ),
            );
        }
    }
    let saga = match call.begin_saga(DurabilityDomain::ControlPlane) {
        Ok(saga) => saga,
        Err(answered) => return *answered,
    };
    let from_ms = report.drop_before_ms.unwrap_or(0);
    let released = release(call, saga, hold, request, report).await;
    if released.is_ok() {
        release_change_stream(state, from_ms).await;
    }
    answer(call.req_id, released)
}

fn answer(req_id: u64, result: Result<ResultPayload, String>) -> Response {
    match result {
        Ok(result) => Response::ok(req_id, result),
        Err(error) => Response::err(req_id, error),
    }
}

/// Let the changes that waited for the external stream go out.
#[cfg(all(feature = "streaming", feature = "cdc-kafka"))]
async fn release_change_stream(state: &Arc<RwLock<ServerState>>, from_ms: u64) {
    use medulla_server_cdc::cdc::CdcStateExt;
    let gone = state
        .read()
        .await
        .cdc_hub()
        .map_or(0, |hub| hub.release_sink(from_ms));
    if gone > 0 {
        tracing::warn!(
            events = gone,
            "more changes waited for the external stream than the feeds hold; the oldest are not \
             sent"
        );
    }
}

#[cfg(not(all(feature = "streaming", feature = "cdc-kafka")))]
async fn release_change_stream(_state: &Arc<RwLock<ServerState>>, _from_ms: u64) {}

/// Release the engine. The audit names the person before the engine starts its work.
async fn release(
    call: AdminSagaCall<'_>,
    saga: AdminSaga,
    hold: &EngineHold,
    request: String,
    report: HoldReport,
) -> Result<ResultPayload, String> {
    let authority = current_admin_saga_authority()?;
    let asked = format!(
        "since_ms={:?};drop_before_ms={:?}",
        report.since_ms, report.drop_before_ms
    );
    let (tenant, principal) = authority.log_owner();
    let audit = AdminAudit {
        tenant,
        principal,
        op: medulla_direct_state::hold::RELEASE_OPERATION,
        request_id: &saga.batch.batch_id,
        asked: &asked,
    };
    call.backend
        .audit_admin(&audit, false)
        .await
        .map_err(|error| {
            tracing::warn!("the release of the engine can not be audited: {error}");
            format!(
                "{}: the release can not be audited, so the engine stays held",
                ServerErrorCode::AuditUnavailable.as_str()
            )
        })?;
    hold.release(Release {
        at_ms: now_ms(),
        by: principal.to_string(),
        request,
        drop_before_ms: report.drop_before_ms,
    })
    .map_err(|refused| refused.to_string())?;
    tracing::warn!("the engine is released: schedules, outbox and work start");
    if let Err(error) = call.backend.audit_admin(&audit, true).await {
        // The reservation names the release and stays without an outcome.
        tracing::warn!("the outcome of the release is not audited: {error}");
    }
    let released = HoldReport {
        held: false,
        released: true,
        ..report
    };
    ResultPayload::of::<ReleaseHold>(released)
        .and_then(|result| finish_admin_saga(call.backend, saga.batch, saga.created_at_ms, result))
}
