//! EH-219 typed WorkItem reads (`GetWorkItem`, `ListWorkItems`), the
//! graph-os MEDULLA-2 control-lease read (`GetControlLease`) and the EH-348 Gap
//! reads (`GapGet`, `GapList`).
//!
//! Dispatch has already resolved the graph, its ACL and placement, and (under
//! raft) made the read linearizable on the placement leader. What this module
//! adds is the tenant rule and the native store call:
//!
//! * the request's `tenant` must equal the VERIFIED carrier tenant. A mismatch
//!   is `ACCESS_DENIED`, never a cross-tenant read -- and unlike the resource
//!   and capacity reads there is no aggregate-reader or `kg:admin` exception:
//!   a WorkItem's caller view belongs to its tenant alone.
//! * rows are read off the redb authority's MVCC snapshot; any other backend
//!   fails closed, because only the redb authority holds native WorkItem rows.
//!   (A build without `redb` does not compile this module at all: the methods
//!   then fall to the "not available in this server build" arm, and `Health`
//!   never advertises them.)

#[cfg(feature = "redb")]
use medulla_persistence::AsRedb;
use std::sync::Arc;

use medulla_work_types_orchestration::work_item_read::{
    WorkItemExtras, WorkItemListRequest, WorkItemReader,
};

use medulla_protocol_contracts::support_04::Response;
use medulla_protocol_contracts::support_04::ResultPayload;
use medulla_server_api::api::persistence::PersistenceBackend;

/// One decoded WorkItem read.
pub enum WorkItemRead {
    SessionUsage {
        tenant: String,
        context_id: String,
        actor: String,
    },
    Checkpoint {
        request: medulla_work_types::run_checkpoint::GetRunCheckpointRequest,
        actor: String,
    },
    RunAdmission {
        tenant: String,
        run_id: String,
        actor: String,
    },
    CurrentPlan {
        tenant: String,
        run_id: String,
        actor: String,
    },
    Get {
        tenant: String,
        work_item_id: String,
        extras: WorkItemExtras,
    },
    /// MEDULLA-DURABLE-KERNEL-R028.2.1: one page of a WorkItem's transition ledger.
    Transitions {
        tenant: String,
        work_item_id: String,
        cursor: Option<String>,
        limit: u32,
    },
    List(WorkItemListRequest),
    /// graph-os MEDULLA-3: a terminal WorkItem and its committed provenance.
    Outcome {
        tenant: String,
        work_item_id: String,
    },
    /// graph-os MEDULLA-5: one page of control leases.
    ControlLeases(medulla_work_types_orchestration::control_lease::ListControlLeasesRequest),
    /// graph-os MEDULLA-2: one native control lease.
    ControlLease {
        tenant: String,
        lease_id: String,
    },
    /// EH-348: one canonical Gap.
    Gap {
        tenant: String,
        gap_id: String,
    },
    /// EH-348: one page of Gaps.
    Gaps(medulla_work_types_orchestration::work_market::GapListRequest),
    /// MEDULLA-DURABLE-KERNEL-R820.3: the receipt of one attempt.
    EffectReceipt(medulla_work_types_orchestration::work_item_read::EffectRecordKey),
    /// MEDULLA-DURABLE-KERNEL-R820.3: the admitted request of one attempt.
    AdmittedRequest(medulla_work_types_orchestration::work_item_read::EffectRecordKey),
    /// MEDULLA-DECISION-ENGINE-R133.7.3: one page of a stored recursive trace.
    /// `content_authorized` is whether the verified caller holds `trace:read-content`.
    TraceCritique {
        query: medulla_decision_program_types::decision::recursive_trace::TraceCritiqueQuery,
        content_authorized: bool,
    },
}

impl WorkItemRead {
    fn tenant(&self) -> &str {
        match self {
            Self::Checkpoint {
                request: medulla_work_types::run_checkpoint::GetRunCheckpointRequest { tenant, .. },
                ..
            }
            | Self::Get { tenant, .. }
            | Self::Transitions { tenant, .. }
            | Self::Outcome { tenant, .. } => tenant,
            Self::CurrentPlan { tenant, .. }
            | Self::RunAdmission { tenant, .. }
            | Self::SessionUsage { tenant, .. } => tenant,
            Self::List(request) => &request.tenant,
            Self::ControlLeases(request) => &request.tenant,
            Self::ControlLease { tenant, .. } | Self::Gap { tenant, .. } => tenant,
            Self::Gaps(request) => &request.tenant,
            Self::EffectReceipt(key) | Self::AdmittedRequest(key) => &key.tenant,
            Self::TraceCritique { query, .. } => &query.tenant,
        }
    }
}

/// The reads that return what hangs on one item, beside [`WorkItemRead::Get`].
impl WorkItemRead {
    /// The `(tenant, work_item_id)` whose content this read returns.
    fn content_of_item(&self) -> Option<(&str, &str)> {
        match self {
            Self::Transitions {
                tenant,
                work_item_id,
                ..
            }
            | Self::Outcome {
                tenant,
                work_item_id,
            } => Some((tenant.as_str(), work_item_id.as_str())),
            Self::EffectReceipt(key) | Self::AdmittedRequest(key) => {
                Some((key.tenant.as_str(), key.work_item_id.as_str()))
            }
            _ => None,
        }
    }

    /// The answer for an item that does not exist.
    fn absent(&self) -> Result<ResultPayload, String> {
        use medulla_protocol_contracts::result_contract::coordination as contract;
        match self {
            Self::Transitions { .. } => {
                ResultPayload::of::<contract::ListWorkItemTransitions>(None)
            }
            Self::Outcome { .. } => ResultPayload::of::<contract::GetWorkItemOutcome>(None),
            Self::EffectReceipt(_) => ResultPayload::of::<contract::GetEffectReceipt>(None),
            _ => ResultPayload::of::<contract::GetAdmittedRequest>(None),
        }
    }
}

/// Answer one WorkItem read for `reader`, whose tenant is the verified carrier tenant.
pub async fn answer(
    req_id: u64,
    graph_name: &str,
    reader: &WorkItemReader,
    persistence: &Option<Arc<dyn PersistenceBackend>>,
    read: WorkItemRead,
) -> Response {
    if let Err(denied) =
        medulla_handler_jobs_workers::native_write_authority::require_carrier_tenant(
            read.tenant(),
            &reader.submitter.tenant,
        )
    {
        medulla_kernel::metrics::process().access_denied();
        return Response::err(req_id, denied);
    }
    // A page bound outside its range is refused at the door, before any store is touched.
    if let WorkItemRead::Transitions {
        tenant,
        work_item_id,
        cursor,
        limit,
    } = &read
    {
        if let Err(invalid) =
            medulla_work_types_orchestration::work_item_read::validate_work_item_transitions(
                tenant,
                work_item_id,
                cursor.as_deref(),
                *limit,
            )
        {
            return Response::err(req_id, invalid);
        }
    }
    let graph = medulla_kernel::persist::sanitize(graph_name);
    let checkpoint = matches!(&read, WorkItemRead::Checkpoint { .. });
    let critique = matches!(&read, WorkItemRead::TraceCritique { .. });
    match serve_native(&graph, persistence, reader, read).await {
        Ok(payload) => Response::ok(req_id, payload),
        Err(error) if preserves_native_refusal(&error, checkpoint, critique) => {
            Response::err(req_id, error)
        }
        Err(error) => Response::err(req_id, format!("WorkItem read failed: {error}")),
    }
}

/// Keep checkpoint claim conflicts and trace critique refusals typed without
/// widening other read contracts.
fn preserves_native_refusal(error: &str, checkpoint: bool, critique: bool) -> bool {
    error.split_once(": ").is_some_and(|(code, _)| {
        code == medulla_method_contract::contract::ServerErrorCode::RunAdmissionUnavailable.as_str()
            || (checkpoint
                && code == medulla_method_contract::contract::EngineErrorCode::Conflict.as_str())
            || (critique && TRACE_CRITIQUE_CODES.contains(&code))
    })
}

/// The refusal codes a `TraceCritique` read returns to the caller unchanged.
const TRACE_CRITIQUE_CODES: &[&str] = &[
    "TRACE_PROJECTION_UNAUTHORIZED",
    "TRACE_STALE_CURSOR",
    "TRACE_SNAPSHOT_MISMATCH",
    "TRACE_INCOMPLETE_ANCESTRY",
    "TRACE_CYCLE",
    "INVALID_ARGUMENT",
];

async fn serve_native(
    graph: &str,
    persistence: &Option<Arc<dyn PersistenceBackend>>,
    reader: &WorkItemReader,
    read: WorkItemRead,
) -> Result<ResultPayload, String> {
    use medulla_protocol_contracts::result_contract::coordination::GapGet;
    use medulla_protocol_contracts::result_contract::coordination::GapList;
    use medulla_protocol_contracts::result_contract::coordination::GetControlLease;
    use medulla_protocol_contracts::result_contract::coordination::GetWorkItem;
    use medulla_protocol_contracts::result_contract::coordination::GetWorkItemOutcome;
    use medulla_protocol_contracts::result_contract::coordination::ListControlLeases;
    use medulla_protocol_contracts::result_contract::coordination::ListWorkItemTransitions;
    use medulla_protocol_contracts::result_contract::coordination::ListWorkItems;
    let backend = persistence
        .as_ref()
        .and_then(|backend| backend.as_redb())
        .ok_or_else(|| NATIVE_UNAVAILABLE.to_string())?;
    // MEDULLA-IDENTITY-R763.4: what hangs on somebody else's item answers as for an absent one.
    if let Some((tenant, work_item_id)) = read.content_of_item().filter(|_| !reader.all_items) {
        let submitter = backend
            .read_work_item(graph, tenant, work_item_id)
            .await?
            .and_then(|item| item.submitter);
        if !reader.sees_content(submitter.as_ref()) {
            return read.absent();
        }
    }
    match read {
        WorkItemRead::RunAdmission {
            tenant,
            run_id,
            actor,
        } => {
            let actor =
                medulla_server_batch_compile::batch_compile::digest::principal_fingerprint(&actor)?;
            ResultPayload::of::<
                medulla_protocol_contracts::result_contract::coordination::GetRunWorkItem,
            >(
                backend
                    .read_run_work_item(graph, &tenant, &run_id, &actor)
                    .await?,
            )
        }
        WorkItemRead::SessionUsage {
            tenant,
            context_id,
            actor,
        } => {
            let actor =
                medulla_server_batch_compile::batch_compile::digest::principal_fingerprint(&actor)?;
            ResultPayload::of::<
                medulla_protocol_contracts::result_contract::coordination::GetSessionUsage,
            >(
                backend
                    .read_session_usage(graph, &tenant, &context_id, &actor)
                    .await?,
            )
        }
        WorkItemRead::Checkpoint { request, actor } => {
            let actor =
                medulla_server_batch_compile::batch_compile::digest::principal_fingerprint(&actor)?;
            ResultPayload::of::<
                medulla_protocol_contracts::result_contract::coordination::GetRunCheckpoint,
            >(backend.read_run_checkpoint(graph, request, &actor).await?)
        }
        WorkItemRead::CurrentPlan {
            tenant,
            run_id,
            actor,
        } => {
            let actor =
                medulla_server_batch_compile::batch_compile::digest::principal_fingerprint(&actor)?;
            ResultPayload::of::<
                medulla_protocol_contracts::result_contract::coordination::GetCurrentPlan,
            >(
                backend
                    .read_current_plan(graph, &tenant, &run_id, &actor)
                    .await?,
            )
        }
        WorkItemRead::Get {
            tenant,
            work_item_id,
            extras,
        } => ResultPayload::of::<GetWorkItem>(
            backend
                .read_work_item(graph, &tenant, &work_item_id)
                .await?
                .and_then(|view| reader.sight(view))
                .map(|view| view.disclosed(extras)),
        ),
        WorkItemRead::Transitions {
            tenant,
            work_item_id,
            cursor,
            limit,
        } => ResultPayload::of::<ListWorkItemTransitions>(
            backend
                .list_work_item_transitions(graph, &tenant, &work_item_id, cursor, limit)
                .await?,
        ),
        WorkItemRead::List(request) => {
            ResultPayload::of::<ListWorkItems>(backend.list_work_items(graph, request).await?)
        }
        WorkItemRead::Outcome {
            tenant,
            work_item_id,
        } => ResultPayload::of::<GetWorkItemOutcome>(
            backend
                .read_work_item_outcome(graph, &tenant, &work_item_id)
                .await?,
        ),
        WorkItemRead::ControlLeases(request) => ResultPayload::of::<ListControlLeases>(
            backend.list_control_leases(graph, request).await?,
        ),
        WorkItemRead::ControlLease { tenant, lease_id } => ResultPayload::of::<GetControlLease>(
            backend
                .read_control_lease(graph, &tenant, &lease_id)
                .await?,
        ),
        WorkItemRead::Gap { tenant, gap_id } => {
            ResultPayload::of::<GapGet>(backend.read_gap(graph, &tenant, &gap_id).await?)
        }
        WorkItemRead::Gaps(request) => {
            ResultPayload::of::<GapList>(backend.list_gaps(graph, request).await?)
        }
        WorkItemRead::EffectReceipt(key) => {
            ResultPayload::of::<
                medulla_protocol_contracts::result_contract::coordination::GetEffectReceipt,
            >(backend.read_effect_receipt(graph, key).await?)
        }
        WorkItemRead::AdmittedRequest(key) => {
            ResultPayload::of::<
                medulla_protocol_contracts::result_contract::coordination::GetAdmittedRequest,
            >(backend.read_admitted_request(graph, key).await?)
        }
        WorkItemRead::TraceCritique {
            query,
            content_authorized,
        } => {
            let page_limit = u32::try_from(
                medulla_server_request_context::knob_config::knobs().trace_critique_page_limit,
            )
            .map_err(|error| error.to_string())?;
            ResultPayload::of::<
                medulla_protocol_contracts::result_contract::coordination::TraceCritique,
            >(
                backend
                    .read_trace_critique(
                        graph,
                        query,
                        reader.clone(),
                        content_authorized,
                        page_limit,
                    )
                    .await?,
            )
        }
    }
}

const NATIVE_UNAVAILABLE: &str = "native WorkItem reads require the redb persistence backend";
