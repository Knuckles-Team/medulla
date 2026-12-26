use super::*;
#[cfg(feature = "redb")]
use medulla_persistence_records::agent_library::AgentLibraryStateExt;
#[cfg(feature = "query")]
use medulla_server_graph_request_boundary::dispatch::shared::timed_read;
async fn route_native_resource_ops(
    ctx: GraphOpRouting<'_>,
    method: Method,
) -> Result<Response, Box<Method>> {
    let req_id = ctx.req_id;
    let graph_name = ctx.graph_name;
    let verified_context = ctx.verified_context;
    let persistence = ctx.persistence;
    #[cfg(feature = "raft")]
    let routed_raft = ctx.routed_raft;
    #[cfg(feature = "raft")]
    let multi_raft = ctx.multi_raft;
    #[cfg(feature = "redb")]
    let graph_incarnation_id = ctx.graph_incarnation_id;
    if medulla_server_request_context::batch_compile::canonical::is_resource_reservation_query_method(&method) {
        return Ok(dispatch_op_resource_reservation_query(
            req_id,
            graph_name,
            verified_context,
            persistence.clone(),
            #[cfg(feature = "raft")]
            multi_raft.clone(),
            #[cfg(feature = "raft")]
            routed_raft.clone(),
            method,
        )
        .await);
    }
    if medulla_server_request_context::batch_compile::canonical::is_capacity_method(&method) {
        return Ok(dispatch_op_capacity_ops(
            NativeOpCtx {
                req_id,
                graph_name,
                verified_context,
                persistence: persistence.clone(),
                core: Arc::clone(ctx.core),
                #[cfg(feature = "raft")]
                multi_raft: multi_raft.clone(),
                #[cfg(feature = "raft")]
                routed_raft: routed_raft.clone(),
            },
            ctx.state_machine_authorized,
            method,
        )
        .await);
    }
    if matches!(
        &method,
        Method::MintWorkItemClaimCapability { .. } | Method::VerifyWorkItemClaimCapability { .. }
    ) {
        return Ok(dispatch_op_workitem_claim_capability(
            NativeOpCtx {
                req_id,
                graph_name,
                verified_context,
                persistence: persistence.clone(),
                core: Arc::clone(ctx.core),
                #[cfg(feature = "raft")]
                multi_raft: multi_raft.clone(),
                #[cfg(feature = "raft")]
                routed_raft: routed_raft.clone(),
            },
            #[cfg(feature = "redb")]
            graph_incarnation_id.clone(),
            method,
        )
        .await);
    }
    Err(Box::new(method))
}

async fn route_native_lifecycle_ops(
    ctx: GraphOpRouting<'_>,
    method: Method,
) -> Result<Response, Box<Method>> {
    let req_id = ctx.req_id;
    let graph_name = ctx.graph_name;
    let caller = ctx.caller;
    let verified_context = ctx.verified_context;
    let core = ctx.core;
    let persistence = ctx.persistence;
    #[cfg(feature = "redb")]
    let agent_library = ctx.state.read().await.agent_library();
    #[cfg(feature = "raft")]
    let routed_raft = ctx.routed_raft;

    // Native development-lane hold/quota authority. The domain handler itself
    // enumerates all six writes and both reads, so dispatch owns no parallel
    // classifier and a future Method cannot fall into a wildcard commit.
    let method = match medulla_handler_jobs_workers::development_lane::try_handle(
        medulla_handler_jobs_workers::development_lane::HandleContext {
            req_id,
            graph_name,
            persistence,
            #[cfg(feature = "raft")]
            multi_raft: ctx.multi_raft,
            #[cfg(feature = "raft")]
            routed_raft,
        },
        method,
    )
    .await
    {
        Ok(response) => return Ok(response),
        Err(method) => method,
    };

    // RF-020 is an authenticated adapter over the same native WorkItem
    // admission transaction. The retained Agent Library owner is resolved
    // before lowering to the existing consensus/local WorkItem authority.
    #[cfg(feature = "redb")]
    let method = match medulla_handler_work_items::delegation::admission::try_handle(
        medulla_handler_work_items::delegation::admission::HandleContext {
            state: ctx.state,
            req_id,
            graph_name,
            caller,
            verified_context,
            core,
            persistence,
            agent_library: &agent_library,
            #[cfg(feature = "raft")]
            routed_raft,
        },
        method,
    )
    .await
    {
        Ok(response) => return Ok(response),
        Err(method) => method,
    };
    #[cfg(not(feature = "redb"))]
    if matches!(&method, Method::KgDelegate { .. }) {
        return Ok(Response::err(
            req_id,
            "kg-delegate requires the redb Agent Library owner",
        ));
    }

    // Governed actions (MEDULLA-UNIFIED-DATA-PLANE-R700.3): register a spec, submit
    // against it; the effects and the run commit as one request-graph batch.
    let method = match medulla_handler_work_items::action::try_handle(
        medulla_handler_work_items::action::HandleContext {
            state: ctx.state,
            req_id,
            graph_name,
            caller,
            verified_context,
            core,
        },
        method,
    )
    .await
    {
        Ok(response) => return Ok(response),
        Err(method) => method,
    };

    // MEDULLA-FEDERATED-QUERY-R085.2: a source-query approval is admitted against the
    // registered source and the verified authority before its native commit. A build
    // without `federation-sql` has no admission, so it refuses rather than commit a wire
    // admission.
    #[cfg(feature = "federation-sql")]
    let method = match medulla_handler_work_items::source_query_approval::try_handle(
        medulla_handler_work_items::source_query_approval::HandleContext {
            state: ctx.state,
            req_id,
            graph_name,
            caller,
            verified_context,
            core,
            persistence,
            #[cfg(feature = "raft")]
            routed_raft,
        },
        method,
    )
    .await
    {
        Ok(response) => return Ok(response),
        Err(method) => method,
    };
    #[cfg(not(feature = "federation-sql"))]
    if matches!(&method, Method::ApproveSourceQuery { .. }) {
        return Ok(Response::err(
            req_id,
            "ApproveSourceQuery requires a federation-sql build",
        ));
    }

    // The WorkItem handler owns its six lifecycle Methods explicitly and keeps
    // their authoritative MutationBatch effect. Submission and reservation
    // operations deliberately fall through to their existing native route.
    let method = match medulla_handler_work_items::work_item::try_handle(
        medulla_handler_work_items::work_item::HandleContext {
            req_id,
            graph_name,
            caller,
            verified_context,
            core,
            persistence,
            #[cfg(feature = "raft")]
            routed_raft,
        },
        method,
    )
    .await
    {
        Ok(response) => return Ok(response),
        Err(method) => method,
    };
    Err(Box::new(method))
}

pub async fn route_native_store_ops(
    ctx: GraphOpRouting<'_>,
    method: Method,
) -> Result<Response, Box<Method>> {
    let req_id = ctx.req_id;
    let graph_name = ctx.graph_name;
    let caller = ctx.caller;
    let verified_context = ctx.verified_context;
    let core = ctx.core;
    let persistence = ctx.persistence;
    #[cfg(feature = "raft")]
    let routed_raft = ctx.routed_raft;
    let method = match hop(|| super::web_ingest::route_web_ingest(ctx, method)).await {
        Ok(response) => return Ok(response),
        Err(method) => *method,
    };
    let method =
        match hop(|| super::meeting_transcript::route_meeting_transcript(ctx, method)).await {
            Ok(response) => return Ok(response),
            Err(method) => *method,
        };
    let method = match hop(|| super::document_ops::route_document_ops(ctx, method)).await {
        Ok(response) => return Ok(response),
        Err(method) => *method,
    };
    let method = match hop(|| super::ingest_readback::route_ingest_readback(ctx, method)).await {
        Ok(response) => return Ok(response),
        Err(method) => *method,
    };
    let method = match hop(|| super::data_prep::route_data_prep(ctx, method)).await {
        Ok(response) => return Ok(response),
        Err(method) => *method,
    };
    let method = match hop(|| super::source_reads::route_source_reads(ctx, method)).await {
        Ok(response) => return Ok(response),
        Err(method) => *method,
    };
    let method = match hop(|| route_source_ingestion_or_resources(ctx, method)).await {
        Ok(response) => return Ok(response),
        Err(method) => *method,
    };
    let method = match hop(|| route_native_lifecycle_ops(ctx, method)).await {
        Ok(response) => return Ok(response),
        Err(method) => *method,
    };

    if matches!(
        &method,
        Method::SubmitWorkItem { .. } | Method::SubmitWorkItems { .. }
    ) || medulla_server_request_context::batch_compile::canonical::is_resource_reservation_method(
        &method,
    ) {
        return Ok(dispatch_op_workitem_submission_or_resources(
            medulla_handler_work_items::work_item::HandleContext {
                req_id,
                graph_name,
                caller,
                verified_context,
                core,
                persistence,
                #[cfg(feature = "raft")]
                routed_raft,
            },
            method,
        )
        .await);
    }
    Err(Box::new(method))
}

/// The typed native read/lease surfaces (EH-219, graph-os MEDULLA-2/MEDULLA-3), then the
/// native resource/capacity routes. Sits in front of `route_native_resource_ops`
/// so the existing router chain gains no branch.
async fn route_native_typed_ops(
    ctx: GraphOpRouting<'_>,
    method: Method,
) -> Result<Response, Box<Method>> {
    #[cfg(feature = "redb")]
    let method = match route_work_item_reads(ctx, method).await {
        Ok(response) => return Ok(response),
        Err(method) => *method,
    };
    if let Some(refusal) = refuse_foreign_native_writes(ctx, &method) {
        return Ok(refusal);
    }
    hop(|| route_native_resource_ops(ctx, method)).await
}

/// EH-219 typed WorkItem reads. A native durable read, so under raft it runs
/// on the current placement leader behind a read barrier -- the same gate the
/// native reservation reads use -- before the handler applies the verified
/// carrier-tenant rule and reads the redb snapshot.
#[cfg(feature = "redb")]
async fn route_work_item_reads(
    ctx: GraphOpRouting<'_>,
    method: Method,
) -> Result<Response, Box<Method>> {
    let read = match method {
        Method::GetShardWriterWidth { tenant } => {
            return Ok(answer_shard_writer_width(ctx, tenant).await);
        }
        method @ (Method::GetRunWorkItem { .. }
        | Method::GetSessionUsage { .. }
        | Method::GetCurrentPlan { .. }) => {
            return route_owner_bound_work_item_reads(ctx, method).await;
        }
        Method::GetWorkItem {
            tenant,
            work_item_id,
            include_submitter,
            include_lease_expiry,
        } => medulla_handler_work_items::work_item_read::WorkItemRead::Get {
            tenant,
            work_item_id,
            extras: medulla_work_types_orchestration::work_item_read::WorkItemExtras {
                submitter: include_submitter,
                lease_expiry: include_lease_expiry,
            },
        },
        Method::ListWorkItemTransitions {
            tenant,
            work_item_id,
            cursor,
            limit,
        } => medulla_handler_work_items::work_item_read::WorkItemRead::Transitions {
            tenant,
            work_item_id,
            cursor,
            limit,
        },
        Method::ListWorkItems {
            tenant,
            cursor,
            limit,
            kind,
            metadata_match,
            submitter,
            include_submitter,
            include_lease_expiry,
        } => medulla_handler_work_items::work_item_read::WorkItemRead::List(
            medulla_work_types_orchestration::work_item_read::WorkItemListRequest {
                tenant,
                cursor,
                limit,
                kind,
                metadata_match,
                submitter,
                extras: medulla_work_types_orchestration::work_item_read::WorkItemExtras {
                    submitter: include_submitter,
                    lease_expiry: include_lease_expiry,
                },
                reader: work_item_reader(&ctx),
            },
        ),
        Method::GetWorkItemOutcome {
            tenant,
            work_item_id,
        } => medulla_handler_work_items::work_item_read::WorkItemRead::Outcome {
            tenant,
            work_item_id,
        },
        Method::GetEffectReceipt { request } => {
            medulla_handler_work_items::work_item_read::WorkItemRead::EffectReceipt(request)
        }
        Method::GetAdmittedRequest { request } => {
            medulla_handler_work_items::work_item_read::WorkItemRead::AdmittedRequest(request)
        }
        Method::TraceCritique { query } => {
            medulla_handler_work_items::work_item_read::WorkItemRead::TraceCritique {
                query,
                content_authorized: ctx.verified_context.allows_action("trace:read-content"),
            }
        }
        Method::ListControlLeases { request } => {
            medulla_handler_work_items::work_item_read::WorkItemRead::ControlLeases(request)
        }
        Method::GetControlLease { tenant, lease_id } => {
            medulla_handler_work_items::work_item_read::WorkItemRead::ControlLease {
                tenant,
                lease_id,
            }
        }
        Method::GetRunCheckpoint { request } => {
            medulla_handler_work_items::work_item_read::WorkItemRead::Checkpoint {
                request,
                actor: ctx.verified_context.principal().to_string(),
            }
        }
        other => return route_gap_reads(ctx, other).await,
    };
    Ok(answer_work_item_read(ctx, read).await)
}

#[cfg(feature = "redb")]
async fn route_gap_reads(ctx: GraphOpRouting<'_>, method: Method) -> Result<Response, Box<Method>> {
    let read = match method {
        Method::GapGet { tenant, gap_id } => {
            medulla_handler_work_items::work_item_read::WorkItemRead::Gap { tenant, gap_id }
        }
        Method::GapList { request } => {
            medulla_handler_work_items::work_item_read::WorkItemRead::Gaps(request)
        }
        other => return Err(Box::new(other)),
    };
    Ok(answer_work_item_read(ctx, read).await)
}

#[cfg(feature = "redb")]
async fn route_owner_bound_work_item_reads(
    ctx: GraphOpRouting<'_>,
    method: Method,
) -> Result<Response, Box<Method>> {
    let actor = ctx.verified_context.principal().to_string();
    let read = match method {
        Method::GetRunWorkItem { tenant, run_id } => {
            medulla_handler_work_items::work_item_read::WorkItemRead::RunAdmission {
                tenant,
                run_id,
                actor,
            }
        }
        Method::GetSessionUsage { tenant, context_id } => {
            medulla_handler_work_items::work_item_read::WorkItemRead::SessionUsage {
                tenant,
                context_id,
                actor,
            }
        }
        Method::GetCurrentPlan { tenant, run_id } => {
            medulla_handler_work_items::work_item_read::WorkItemRead::CurrentPlan {
                tenant,
                run_id,
                actor,
            }
        }
        other => return Err(Box::new(other)),
    };
    Ok(answer_work_item_read(ctx, read).await)
}

/// Who reads: the verified caller, and whether all items of its tenant are open to it
/// (MEDULLA-IDENTITY-R763.4).
#[cfg(feature = "redb")]
fn work_item_reader(
    ctx: &GraphOpRouting<'_>,
) -> medulla_work_types_orchestration::work_item_read::WorkItemReader {
    #[cfg(feature = "security")]
    let all_items = medulla_server_auth::access::holds_right_on_all_work_items(
        ctx.rls,
        ctx.verified_context,
        ctx.graph_name,
        medulla_identity_core_types::acl::RbacAction::Read,
    );
    // A build without identities has one owner.
    #[cfg(not(feature = "security"))]
    let all_items = true;
    medulla_work_types_orchestration::work_item_read::WorkItemReader {
        submitter: medulla_server_request_identity::work_item_submitter::submitter_of(
            ctx.verified_context,
        ),
        all_items,
    }
}

#[cfg(feature = "redb")]
async fn answer_work_item_read(
    ctx: GraphOpRouting<'_>,
    read: medulla_handler_work_items::work_item_read::WorkItemRead,
) -> Response {
    #[cfg(feature = "raft")]
    if let Err(response) = enforce_native_read_leadership(
        ctx.req_id,
        ctx.graph_name,
        ctx.multi_raft.as_ref(),
        ctx.routed_raft.as_ref(),
        "WorkItem reads require the current placement leader",
        "WorkItem read linearizability barrier failed",
    )
    .await
    {
        return *response;
    }
    let reader = work_item_reader(&ctx);
    medulla_handler_work_items::work_item_read::answer(
        ctx.req_id,
        ctx.graph_name,
        &reader,
        ctx.persistence,
        read,
    )
    .await
}

/// MEDULLA-DURABLE-KERNEL-R077: the configured shard-writer width, behind the
/// same placement-leader gate as the WorkItem reads.
#[cfg(feature = "redb")]
async fn answer_shard_writer_width(ctx: GraphOpRouting<'_>, tenant: String) -> Response {
    #[cfg(feature = "raft")]
    if let Err(response) = enforce_native_read_leadership(
        ctx.req_id,
        ctx.graph_name,
        ctx.multi_raft.as_ref(),
        ctx.routed_raft.as_ref(),
        "shard-writer width reads require the current placement leader",
        "shard-writer width read linearizability barrier failed",
    )
    .await
    {
        return *response;
    }
    medulla_handler_jobs_workers::worker_admission::answer_shard_writer_width(
        ctx.req_id,
        &tenant,
        ctx.verified_context.tenant(),
        ctx.persistence,
    )
}

/// Every WorkItem-kernel write binds its body tenant to the verified carrier
/// tenant, and `fleet.` broker streams take writes only from the fleet event
/// authority (`handlers::native_write_authority`). Replicated state-machine
/// applies were checked when proposed. A permitted write falls through
/// (`None`).
fn refuse_foreign_native_writes(ctx: GraphOpRouting<'_>, method: &Method) -> Option<Response> {
    use medulla_handler_jobs_workers::native_write_authority::{
        refuse_foreign_native_write, FleetAuthority, FLEET_EVENT_ACTION,
    };
    if ctx.state_machine_authorized {
        return None;
    }
    let verified = ctx.verified_context;
    let fleet_authority =
        if verified.allows_action(FLEET_EVENT_ACTION) || verified.allows_action("kg:admin") {
            FleetAuthority::Held
        } else {
            FleetAuthority::Absent
        };
    let denied = refuse_foreign_native_write(method, verified.tenant(), fleet_authority).err()?;
    medulla_kernel::metrics::process().access_denied();
    Some(Response::err(ctx.req_id, denied))
}

/// RF-ADR-009 source ingestion is graph-scoped and therefore reaches this
/// route only after graph ACL, tenant binding, lazy-open and placement lookup.
/// It prepares raw CAS + one ChangeEnvelope, then delegates the actual commit
/// to the existing ChangeEnvelope authority. Non-source methods continue into
/// the resource router without duplicating the dispatch-chain control flow.
async fn route_source_ingestion_or_resources(
    ctx: GraphOpRouting<'_>,
    method: Method,
) -> Result<Response, Box<Method>> {
    let source_method = match method {
        Method::LineageIngest { events } => {
            return Ok(super::lineage_ingest::route_lineage_ingest(ctx, events).await);
        }
        Method::SourceIngest { request, full } => {
            // MEDULLA-INGEST-WORKER-R605.3: routing runs before graph resolution.
            if let Some(graph) = ingest_reroute(&ctx, request.as_batch()).await {
                return Ok(boxed(dispatch_graph_op(
                    ctx.state,
                    &graph,
                    ctx.req_id,
                    ctx.caller,
                    ctx.verified_context,
                    Method::SourceIngest { request, full },
                ))
                .await);
            }
            // MEDULLA-INGEST-WORKER-R002.14: a sample extraction commits to its staging graph.
            // route_staging re-dispatches this same batch on the staging graph, where the
            // header must survive so the ingest reads the proposal the staging graph holds;
            // the staging route runs only when the request is not already on that graph.
            if let Some(target) = staging_target(request.as_batch()) {
                if ctx.graph_name != target.graph_name().as_str() {
                    return Ok(route_staging(ctx, *request, full, target).await);
                }
            }
            SourceIngestionRoute::Ingest { request, full }
        }
        Method::SourceIngestStatus { connector, stream } => SourceIngestionRoute::Status(
            medulla_ingest_job_types::source_ingestion::SourceIngestStatusRequest {
                connector,
                stream,
            },
        ),
        Method::IndexRepository {
            files_msgpack,
            scope: Some(scope),
        } => SourceIngestionRoute::IndexRepository {
            files_msgpack,
            scope,
        },
        method => return hop(|| route_native_typed_ops(ctx, method)).await,
    };
    hop(|| route_source_ingestion_dispatch(ctx, source_method)).await
}

/// The shapes document of a staging graph: no shape of its own, so ICV `record` has a policy to
/// log against while the proposal alone defines what the sample may state.
#[cfg(feature = "shacl")]
const STAGING_SHAPES: &str = "@prefix sh: <http://www.w3.org/ns/shacl#> .";

/// The staging target the header of a `facts` batch names, if any.
fn staging_target(
    batch: &medulla_ingest_job_types::source_ingestion::SourceIngestionBatch,
) -> Option<medulla_ingestion_types::extracted_fact::StagingTarget> {
    use medulla_ingest_job_types::source_ingestion::batch_kind::SourceBatchExtension;
    let Some(SourceBatchExtension::Facts(body)) = batch.extension.as_ref() else {
        return None;
    };
    medulla_handler_ingest_source::source_ingestion::facts::decode_facts(body)
        .ok()
        .and_then(|decoded| decoded.batch.staging)
}

/// A staged sample extraction needs the ontology-modelling surface, which exists only with the
/// `blob` and `decide` features: refuse it rather than commit it to the request graph.
#[cfg(not(all(feature = "blob", feature = "decide")))]
async fn route_staging(
    ctx: GraphOpRouting<'_>,
    _request: medulla_ingest_job_types::source_ingestion::SourceIngestionRequest,
    _full: bool,
    _target: medulla_ingestion_types::extracted_fact::StagingTarget,
) -> Response {
    Response::err(
        ctx.req_id,
        "METHOD_NOT_YET_SERVED: staged sample extraction requires the blob and decide features",
    )
}

/// Route a staged sample extraction (MEDULLA-INGEST-WORKER-R002.14): the sample and the proposal
/// must be this tenant's, the staging graph is created from the proposal, and the batch then
/// commits there and never in the request graph.
#[cfg(all(feature = "blob", feature = "decide"))]
async fn route_staging(
    ctx: GraphOpRouting<'_>,
    request: medulla_ingest_job_types::source_ingestion::SourceIngestionRequest,
    full: bool,
    target: medulla_ingestion_types::extracted_fact::StagingTarget,
) -> Response {
    use medulla_method_contract::contract::ServerErrorCode;
    let refuse = |code: ServerErrorCode, detail: String| {
        Response::err(ctx.req_id, format!("{}: {detail}", code.as_str()))
    };
    let held = |node_id: String| {
        ctx.core
            .get_node_properties(&node_id)
            .and_then(|blob| medulla_types::msgpack::decode_property_value(&blob).ok())
    };
    let sample = held(medulla_ingestion_types::ontology_sample::sample_node_id(
        &target.sample_id,
    ));
    if !sample.is_some_and(|sample| {
        super::ontology_modelling::sample_in_tenant(&sample, ctx.tenant_scope)
    }) {
        return refuse(
            ServerErrorCode::SampleUnknown,
            format!("no sample {}", target.sample_id),
        );
    }
    let Some(proposal) = held(
        medulla_handler_ingest_documents::source_ingestion::proposals::proposal_node_id(
            &target.proposal_id,
        ),
    )
    .and_then(|node| node.get("proposal").cloned())
    .and_then(|value| {
        serde_json::from_value::<medulla_ingestion_types::ontology_proposal::OntologyProposal>(
            value,
        )
        .ok()
    }) else {
        return refuse(
            ServerErrorCode::ProposalUnknown,
            format!("no proposal {}", target.proposal_id),
        );
    };
    let staging = target.graph_name();
    if let Err(error) = medulla_server_api::api::reentry::ensure_internal_global_graph(
        ctx.state,
        ctx.req_id,
        ctx.verified_context,
        &staging,
        &staging,
    )
    .await
    {
        return Response::err(ctx.req_id, error);
    }
    // The staging graph's name carries no tenant, so graph creation grants the caller nothing on
    // it. The caller (whose tenant owns the sample, checked above) gets read and write on exactly
    // this graph, so every write below runs under its own context.
    #[cfg(feature = "security")]
    {
        let mut guard = medulla_server_api::state::timed_write(ctx.state).await;
        if let Err(error) = guard
            .isolation
            .provision_exact_graph_access(&staging, ctx.verified_context.agent_id())
        {
            return Response::err(ctx.req_id, format!("ACCESS_DENIED: staging graph: {error}"));
        }
    }
    // The staging graph runs ICV mode `record` (MEDULLA-UNIFIED-DATA-PLANE-R794): a violation is
    // logged and never refused, so admission keeps each rejected candidate.
    #[cfg(feature = "shacl")]
    {
        let graph_target = super::super::graph_client::GraphTarget {
            graph: &staging,
            req_id: ctx.req_id,
            caller: ctx.caller,
            verified: ctx.verified_context,
        };
        if let Err(error) = boxed(super::super::graph_client::write(
            ctx.state,
            &graph_target,
            Method::IcvConfigure {
                graph: None,
                mode: "record".to_string(),
                inferences: false,
                shapes: STAGING_SHAPES.to_string(),
            },
        ))
        .await
        {
            return Response::err(ctx.req_id, error);
        }
    }
    let node = serde_json::json!({
        "type": "StagingOntology",
        "proposal_id": target.proposal_id,
        "triples": proposal.to_triples(),
    });
    let properties_msgpack = match rmp_serde::to_vec_named(&node) {
        Ok(bytes) => bytes,
        Err(error) => return Response::err(ctx.req_id, format!("INTERNAL: {error}")),
    };
    let graph_target = super::super::graph_client::GraphTarget {
        graph: &staging,
        req_id: ctx.req_id,
        caller: ctx.caller,
        verified: ctx.verified_context,
    };
    if let Err(error) = boxed(super::super::graph_client::write(
        ctx.state,
        &graph_target,
        Method::AddNode {
            node_id: medulla_handler_ingest_source::source_ingestion::facts::STAGING_ONTOLOGY_NODE
                .to_string(),
            properties_msgpack,
        },
    ))
    .await
    {
        return Response::err(ctx.req_id, error);
    }
    boxed(dispatch_graph_op(
        ctx.state,
        &staging,
        ctx.req_id,
        ctx.caller,
        ctx.verified_context,
        Method::SourceIngest {
            request: Box::new(request),
            full,
        },
    ))
    .await
}

fn boxed<'a, T>(
    future: impl std::future::Future<Output = T> + Send + 'a,
) -> std::pin::Pin<Box<dyn std::future::Future<Output = T> + Send + 'a>> {
    Box::pin(future)
}

/// The graph a source batch is routed to when it is not the request graph
/// (MEDULLA-INGEST-WORKER-R605.2, R605.3). The connector and tenant routing records live in the
/// control graph (`default_ingest_graph`); with none, the request graph is the default, so a
/// batch addressed to a graph stays there. The one routing function is `route_ingest_graph`.
async fn ingest_reroute(
    ctx: &GraphOpRouting<'_>,
    batch: &medulla_ingest_job_types::source_ingestion::SourceIngestionBatch,
) -> Option<String> {
    use medulla_ingestion_types::ingest_drain::{
        route_ingest_graph, route_node_id, RouteInputs, RouteScope,
    };
    let control = medulla_server_request_context::knob_config::default_ingest_graph();
    let target = super::super::graph_client::GraphTarget {
        graph: control,
        req_id: ctx.req_id,
        caller: ctx.caller,
        verified: ctx.verified_context,
    };
    let tenant = ctx.verified_context.tenant();
    let mut named: [Option<String>; 2] = [None, None];
    for (slot, (scope, key)) in [
        (RouteScope::Source, batch.connector.as_str()),
        (RouteScope::Tenant, tenant),
    ]
    .into_iter()
    .enumerate()
    {
        let Some(id) = route_node_id(scope, key) else {
            continue;
        };
        let properties = boxed(super::super::graph_client::read_node(
            ctx.state, &target, &id,
        ))
        .await
        .ok()
        .flatten();
        named[slot] = properties
            .filter(|properties| {
                properties
                    .get("tenant_id")
                    .and_then(serde_json::Value::as_str)
                    == Some(tenant)
            })
            .and_then(|properties| {
                properties
                    .get("graph")
                    .and_then(serde_json::Value::as_str)
                    .map(str::to_string)
            });
    }
    let route = route_ingest_graph(&RouteInputs {
        source: named[0].as_deref(),
        repository: None,
        tenant: named[1].as_deref(),
        default: ctx.graph_name,
    })
    .ok()?;
    (route.graph() != ctx.graph_name).then(|| route.graph().to_string())
}

async fn route_source_ingestion_dispatch(
    ctx: GraphOpRouting<'_>,
    source_method: SourceIngestionRoute,
) -> Result<Response, Box<Method>> {
    let (placement_epoch, fencing_token) = match source_ingestion_route_fence(&ctx).await {
        Ok(fence) => fence,
        Err(response) => return Ok(*response),
    };

    let response = match source_method {
        SourceIngestionRoute::Status(request) => route_source_ingestion_status(ctx, request).await,
        SourceIngestionRoute::Ingest { request, full } => {
            let (state, verified) = (ctx.state, ctx.verified_context);
            let connector = request.as_batch().connector.clone();
            let response = hop(|| {
                route_source_ingestion_request(ctx, *request, placement_epoch, fencing_token)
            })
            .await;
            if full {
                response
            } else {
                previous_release_answer(state, verified, &connector, response).await
            }
        }
        SourceIngestionRoute::IndexRepository {
            files_msgpack,
            scope,
        } => {
            super::repository_index::route_repository_index(
                ctx,
                files_msgpack,
                scope,
                placement_epoch,
                fencing_token,
            )
            .await
        }
    };
    Ok(response)
}

/// The answer of a client that did not ask for the full one (MEDULLA-CONTRACT-R081.5).
#[cfg(all(feature = "redb", feature = "blob"))]
async fn previous_release_answer(
    state: &Arc<RwLock<ServerState>>,
    verified: &VerifiedRequestContext,
    connector: &medulla_method_contract::contract::ResourceId,
    response: Response,
) -> Response {
    medulla_handler_ingest_documents::source_ingestion::previous_release::answer(
        state, verified, connector, response,
    )
    .await
}

/// Without both features no batch is accepted, so every response is a refusal already.
#[cfg(not(all(feature = "redb", feature = "blob")))]
async fn previous_release_answer(
    _state: &Arc<RwLock<ServerState>>,
    _verified: &VerifiedRequestContext,
    _connector: &medulla_method_contract::contract::ResourceId,
    response: Response,
) -> Response {
    response
}

async fn route_source_ingestion_status(
    ctx: GraphOpRouting<'_>,
    request: medulla_ingest_job_types::source_ingestion::SourceIngestStatusRequest,
) -> Response {
    let Some(persistence) = ctx.persistence.as_ref() else {
        return Response::err(
            ctx.req_id,
            "source ingestion status requires durable persistence",
        );
    };
    medulla_handler_ingest_documents::source_ingestion::status(
        ctx.req_id,
        ctx.graph_name,
        ctx.tenant_scope,
        ctx.verified_context,
        persistence,
        request,
    )
    .await
}

/// The subclass closure the graph's reasoning cascade holds, handed to the grounding cache so it
/// reads the closure the reasoner already computed instead of building a second one
/// (MEDULLA-INGEST-WORKER-R701.9). `None` when the graph is not opted in to the cascade.
fn reasoner_subclass_closure(
    ctx: &GraphOpRouting<'_>,
) -> Option<Arc<std::collections::BTreeMap<String, std::collections::BTreeSet<String>>>> {
    #[cfg(feature = "streaming")]
    {
        ctx.cdc
            .as_ref()?
            .reasoning_closure(ctx.graph_name)
            .map(Arc::new)
    }
    #[cfg(not(feature = "streaming"))]
    {
        let _ = ctx;
        None
    }
}

/// Whether a source batch lets other commits land while it is prepared.
#[derive(Clone, Copy, PartialEq, Eq)]
enum SourceBatchLane {
    /// The graph write lane is free while the batch is prepared.
    Shared,
    /// The batch holds the graph write lane from the version read to its commit.
    Held,
}

/// Prepare one source batch at the graph's current version and apply its envelope. The outer
/// error is a refusal to prepare; an apply refusal is the returned response.
async fn apply_source_batch(
    ctx: GraphOpRouting<'_>,
    request: &medulla_ingest_job_types::source_ingestion::SourceIngestionRequest,
    placement_epoch: u64,
    fencing_token: Option<u64>,
    lane: SourceBatchLane,
) -> Result<
    (
        medulla_handler_ingest_documents::source_ingestion::PreparedSourceIngestion,
        Response,
    ),
    Box<Response>,
> {
    // Stamp the batch from the authoritative scope version, not the RAM
    // projection alone: a durable scope write the projection missed would
    // otherwise make the kernel refuse this batch as STALE_VERSION
    // (MEDULLA-DURABLE-KERNEL-R031.2).
    // The read accounts a durable commit the projection missed, which writes the
    // projection: it runs under the graph lock, which a `Shared` batch releases here.
    let held = crate::dispatch::change_envelope::lock_graph_for_lowering(ctx.graph_name).await;
    let graph_version = match super::repository_index::stamped_graph_version(
        ctx.persistence.as_ref(),
        ctx.graph_name,
        ctx.core,
    )
    .await
    {
        Ok(version) => version,
        Err(error) => return Err(Box::new(Response::err(ctx.req_id, error))),
    };
    let held = (lane == SourceBatchLane::Held).then_some(held);
    let prepared = match medulla_handler_ingest::source_ingestion::prepare(
        medulla_handler_ingest_documents::source_ingestion::PrepareContext {
            state: ctx.state,
            request_id: ctx.req_id,
            graph_name: ctx.graph_name,
            tenant_scope: ctx.tenant_scope,
            verified: ctx.verified_context,
            graph_version,
            placement_epoch,
            fencing_token,
            schema_sources: ctx.core.schema_sources(),
            core: Arc::clone(ctx.core),
            subclass_closure: reasoner_subclass_closure(&ctx),
        },
        request.clone(),
    )
    .await
    {
        Ok(prepared) => prepared,
        Err(error) => return Err(Box::new(Response::err(ctx.req_id, error))),
    };
    let envelope = prepared.envelope.clone();
    // A source writes the records it owns also where it marked them itself
    // (MEDULLA-IDENTITY-R944). The writes are judged in this task.
    let response = medulla_kernel::kernel::dispatch_support::with_marked_row_work(
        medulla_kernel::kernel::dispatch_support::MarkedRowWork::SourceSync,
        async {
            match held {
                Some(held) => {
                    crate::dispatch::change_envelope::apply_lowered_change_envelope(
                        ctx, held, envelope,
                    )
                    .await
                }
                None => {
                    crate::dispatch::change_envelope::apply_one_change_envelope(ctx, envelope).await
                }
            }
        },
    )
    .await;
    // A writer that lost the stream to a concurrent batch is owed
    // STALE_CONTENT_VERSION, not the kernel's bare WRITE_CONFLICT.
    let response = match (response.refusal_text(), ctx.persistence.as_ref()) {
        (Some(text), Some(persistence)) if text.contains("WRITE_CONFLICT:") => Response::err(
            ctx.req_id,
            crate::dispatch::change_envelope::stale_content_or(
                persistence.as_ref(),
                &medulla_kernel::persist::sanitize(ctx.graph_name),
                &prepared.envelope,
                text,
            )
            .await,
        ),
        // MEDULLA-INGEST-WORKER-R910.4: a page whose expected previous checkpoint is not the
        // position the stream holds is a stale content version; the cursor refusal of the
        // shared store check stays the code of every other caller.
        (Some(text), _) if text.contains("STALE_CURSOR:") => Response::err(
            ctx.req_id,
            format!(
                "STALE_CONTENT_VERSION: object '{}' expected previous checkpoint does not match ({text})",
                prepared.envelope.content_version.object_id
            ),
        ),
        _ => response,
    };
    Ok((prepared, response))
}

async fn route_source_ingestion_request(
    ctx: GraphOpRouting<'_>,
    request: medulla_ingest_job_types::source_ingestion::SourceIngestionRequest,
    placement_epoch: u64,
    fencing_token: Option<u64>,
) -> Response {
    // A transcripts batch also becomes engine memory once its thread is committed
    // (MEDULLA-DECISION-ENGINE-R617.3). The projection is read before the commit; an
    // error in it surfaces only after the thread commit, so a malformed batch keeps the refusal
    // `prepare` gives it.
    #[cfg(feature = "query")]
    let conversation = medulla_handler_ingest_documents::source_ingestion::conversation_of(
        ctx.tenant_scope,
        &request,
    );
    // The caller names no graph version: a commit that lands between the preparation and the
    // apply is not its conflict to correct, so an overtaken batch is prepared
    // again with the write lane held. The batch id is the request's digest, so a repeat never
    // commits twice.
    let apply = |lane| apply_source_batch(ctx, &request, placement_epoch, fencing_token, lane);
    let mut applied = apply(SourceBatchLane::Shared).await;
    if applied.as_ref().is_ok_and(|(_, response)| {
        response
            .refusal_text()
            .is_some_and(|text| text.contains("WRITE_CONFLICT:"))
    }) {
        applied = apply(SourceBatchLane::Held).await;
    }
    let (mut prepared, response) = match applied {
        Ok(applied) => applied,
        Err(refused) => return *refused,
    };
    // The receipt of an `Ontology` batch counts the entailments of the nodes it wrote
    // (MEDULLA-INGEST-WORKER-R921.8): the count after the commit, or `0` and pending while the
    // graph's entailments are stale. R921.6 owes the batch's entailments a materialization the
    // receipt counts: the maintainer below stores them on the focus nodes before the count, so
    // a Fresh count is final — a zero count after a successful maintenance is an honest empty
    // entailment set, never a frozen "absent".
    if response.refusal_text().is_none() && !prepared.entailment_focus().is_empty() {
        #[cfg(all(feature = "blob", feature = "redb"))]
        {
            let maintained =
                medulla_handler_ingest_repository::entailment_maintainer::maintain_admitted_entailments(
                    ctx.core,
                    prepared.entailment_focus(),
                );
            tracing::debug!(
                graph = ctx.graph_name,
                maintained,
                "ontology entailments maintained"
            );
        }
        let (entailed, pending) =
            match medulla_server_batch_compile::icv_guard::resolve_entailments(
                ctx.state,
                ctx.core,
                ctx.graph_name,
            )
            .await
            {
                // The maintainer above has just derived those of the batch: the projection that follows
                // the commit changes nothing about them.
                Ok(
                    medulla_server_batch_compile::icv_guard::EntailmentFreshness::Fresh
                    | medulla_server_batch_compile::icv_guard::EntailmentFreshness::Behind,
                ) => (
                    medulla_server_batch_compile::icv_guard::stored_entailment_count(
                        ctx.core,
                        prepared.entailment_focus(),
                    ),
                    false,
                ),
                _ => (0, true),
            };
        prepared.record_entailments(entailed, pending);
    }
    let new_chunks = prepared.new_chunks().to_vec();
    let response = medulla_handler_ingest_documents::source_ingestion::finish(prepared, response);
    if response.error.is_some() {
        return response;
    }
    extract_on_ingest(&ctx, &new_chunks).await;
    // Memory is a `query` surface (`memory_ingest` embeds through the query-gated embedder).
    #[cfg(feature = "query")]
    let response = {
        let conversation = match conversation {
            Ok(Some(conversation)) => conversation,
            Ok(None) => return response,
            Err(error) => return Response::err(ctx.req_id, error),
        };
        match remember_thread_of(&ctx, &conversation).await {
            Ok(()) => response,
            Err(error) => Response::err(ctx.req_id, error),
        }
    };
    response
}

/// Extraction on ingest (MEDULLA-INGEST-WORKER-R921.4): after a document-class commit, enqueue the
/// existing per-chunk `Extraction` job for each new chunk, when the knob `ingest.extract_on_ingest`
/// is on and the graph holds an admitted ontology. The enqueue never undoes the commit; a refusal
/// is logged and the chunks are enqueued again by the next batch that carries them.
async fn extract_on_ingest(ctx: &GraphOpRouting<'_>, new_chunks: &[String]) {
    #[cfg(all(feature = "query", feature = "modality-serving"))]
    {
        if new_chunks.is_empty() {
            return;
        }
        let enabled = medulla_server_request_context::knob_config::knobs().ingest_extract_on_ingest;
        // One job per chunk, ids keyed on the document and the ordinal: a replay enqueues nothing new.
        let by_document = medulla_handler_ingest_source::source_ingestion::facts::extraction_plan(
            enabled,
            enabled
                && medulla_handler_ingest_source::source_ingestion::facts::ontology_inputs(
                    &ctx.core.schema_sources(),
                    None,
                )
                .is_ok(),
            new_chunks,
        );
        for (document, chunks) in &by_document {
            for warning in
                super::web_ingest::enqueue_extraction(*ctx, document, "ingest", chunks).await
            {
                tracing::warn!(document, %warning, "extraction enqueue");
            }
        }
    }
    #[cfg(not(all(feature = "query", feature = "modality-serving")))]
    let _ = (ctx, new_chunks);
}

/// Write the memory of a committed transcript thread through the memory surface
/// (MEDULLA-DECISION-ENGINE-R617.3). The writes are their own commits under the request's
/// tenant and principal; replaying the batch writes nothing new.
#[cfg(feature = "query")]
async fn remember_thread_of(
    ctx: &GraphOpRouting<'_>,
    conversation: &medulla_work_types::memory::ConversationRecord,
) -> Result<(), String> {
    // A transcript batch rides `SourceIngest`, which is not gateway-routed, so
    // the dispatch capture deliberately skipped the authz context for this
    // request (the isolation-layer clone is not free across the ~330
    // non-routed methods). The memory surface re-derives its own authz
    // decision from the graph facts, so a thread whose batch already committed
    // resolves them here under the registry read lock instead of being refused
    // after the fact (MEDULLA-DECISION-ENGINE-R617.3).
    let authority: (
        medulla_isolation::isolation::IsolationLayer,
        medulla_protocol_contracts::support_04::GraphType,
        Option<String>,
    ) = match ctx.gateway_authz_ctx.as_ref() {
        Some((isolation, graph_type, owner)) => (isolation.clone(), *graph_type, owner.clone()),
        None => {
            let s = timed_read(ctx.state).await;
            let entry = s
                .registry
                .get(ctx.graph_name)
                .ok_or_else(|| format!("unknown graph '{}'", ctx.graph_name))?;
            (s.isolation.clone(), entry.graph_type, entry.owner.clone())
        }
    };
    let (isolation, graph_type, owner) = authority;
    let principal = ctx.verified_context.principal_persistence_id();
    let mutation_ctx = medulla_server_mutation::mutation::MutationCtx {
        status_writer: medulla_types::edit_machine::StatusWriter::Caller,
        anonymous: !ctx.verified_context.is_authenticated(),
        req_id: ctx.req_id,
        caller: ctx.caller,
        principal: Some(principal.as_str()),
        read_authority: None,
        attempt_nonce: None,
        idempotency_key: ctx.verified_context.idempotency_key(),
        tenant_scope: ctx.tenant_scope,
        graph_name: ctx.graph_name,
        graph_type,
        owner: owner.as_deref(),
        importing: None,
        isolation: &isolation,
        core: ctx.core,
        persistence: ctx.persistence.as_ref(),
        #[cfg(feature = "streaming")]
        cdc: ctx.cdc.as_ref(),
        materialization_manifest: ctx.materialization_manifest.as_ref(),
        write_coalescer: None,
    };
    // The turns this call stores for the first time are the ones that enqueue a derive job
    // (MEDULLA-DECISION-ENGINE-R651.11): a replay of the thread finds them stored and adds none.
    #[cfg(feature = "jobs")]
    let fresh = fresh_turns(ctx, conversation).await;
    // MEDULLA-CONTRACT-R067.15: `memory_ingest` exists only with `query` (it
    // embeds through the query-gated server-ops embedder), so the sealing call
    // follows the same feature as the module.
    #[cfg(feature = "query")]
    medulla_handler_graph::graph_ops::memory_ingest::remember_thread(&mutation_ctx, conversation)
        .await?;
    #[cfg(feature = "jobs")]
    if !fresh.is_empty() {
        let outcome =
            super::memory_derive::enqueue_derivations(super::memory_derive::EnqueueRequest {
                state: ctx.state,
                graph_name: ctx.graph_name,
                req_id: ctx.req_id,
                caller: ctx.caller,
                verified_context: ctx.verified_context,
                fresh,
            })
            .await;
        if !outcome.refused.is_empty() {
            tracing::error!(codes = ?outcome.refused, "derive enqueue refused; the turns are committed");
        }
    }
    Ok(())
}

/// The ids of the thread's turns that name a speaker and are not yet stored.
#[cfg(feature = "jobs")]
async fn fresh_turns(
    ctx: &GraphOpRouting<'_>,
    conversation: &medulla_work_types::memory::ConversationRecord,
) -> std::collections::BTreeSet<String> {
    let Ok(records) = conversation.to_memory_records() else {
        return std::collections::BTreeSet::new();
    };
    let current = ctx.state.read().await;
    let Some(entry) = current.registry.get(ctx.graph_name) else {
        return std::collections::BTreeSet::new();
    };
    records
        .into_iter()
        .filter(|record| record.speaker.is_some())
        .filter(|record| {
            let node = medulla_handler_graph_gateway::graph_ops::memory_surface::node_id(
                ctx.tenant_scope,
                record.memory_id.as_str(),
            );
            entry.core.get_node_properties(&node).is_none()
        })
        .map(|record| record.memory_id.as_str().to_string())
        .collect()
}

enum SourceIngestionRoute {
    Ingest {
        request: Box<medulla_ingest_job_types::source_ingestion::SourceIngestionRequest>,
        full: bool,
    },
    Status(medulla_ingest_job_types::source_ingestion::SourceIngestStatusRequest),
    /// EH-280 — a branch-aware batch commits its projection through the
    /// same placement fence and ChangeEnvelope authority as source ingestion.
    IndexRepository {
        files_msgpack: Vec<u8>,
        scope: Box<medulla_ingestion_types::ingestion_wire::IndexRepositoryScope>,
    },
}

#[cfg(feature = "raft")]
pub async fn source_ingestion_route_fence(
    ctx: &GraphOpRouting<'_>,
) -> Result<(u64, Option<u64>), Box<Response>> {
    let Some(routed) = ctx.routed_raft.as_ref() else {
        return Ok((0, None));
    };
    let leader = routed.handle.current_leader().await;
    if leader != Some(routed.handle.node_id) {
        return Err(Box::new(Response::stale_route(
            ctx.req_id,
            ctx.graph_name,
            routed.group_id,
            routed.epoch,
            leader,
            "Source ingestion requires the current placement leader",
        )));
    }
    Ok((routed.epoch, Some(routed.group_id)))
}

#[cfg(not(feature = "raft"))]
pub async fn source_ingestion_route_fence(
    _ctx: &GraphOpRouting<'_>,
) -> Result<(u64, Option<u64>), Box<Response>> {
    Ok((0, None))
}

/// The remaining authority-bearing surfaces, all resolved AFTER graph ACL,
/// lazy materialization and placement: the series-write fence, the knowledge
/// stream, time series, audit verification/inclusion, served modality, and the
/// Raft write-routing barrier.
///
/// Returns `Err(method)` for a method this router does not own, so
/// `route_graph_op_method` can offer it to the next one.
#[allow(unused_variables)]
pub async fn route_graph_authority_surfaces(
    ctx: GraphOpRouting<'_>,
    method: Method,
) -> Result<Response, Box<Method>> {
    let method = match route_graph_placement_surfaces(ctx, method).await {
        Ok(response) => return Ok(response),
        Err(method) => *method,
    };
    let method = match route_graph_audit_and_modality(ctx, method).await {
        Ok(response) => return Ok(response),
        Err(method) => *method,
    };
    #[cfg(feature = "raft")]
    if let Some(routed) = ctx
        .routed_raft
        .clone()
        .filter(|_| medulla_server_api::mutation_apply::is_durable_mutation(&method))
    {
        return Ok(dispatch_op_raft_write_routing_barrier(
            RaftWriteBarrierCtx {
                state: ctx.state,
                req_id: ctx.req_id,
                graph_name: ctx.graph_name,
                verified_context: ctx.verified_context,
                tenant_scope: ctx.tenant_scope,
                graph_type: ctx.graph_type,
            },
            routed,
            method,
        )
        .await);
    }
    Err(Box::new(method))
}

#[allow(unused_variables)]
async fn route_graph_placement_surfaces(
    ctx: GraphOpRouting<'_>,
    method: Method,
) -> Result<Response, Box<Method>> {
    #[cfg(all(feature = "raft", feature = "tsdb"))]
    if let Some(stale) = dispatch_op_tsdb_write_fence(
        ctx.req_id,
        ctx.graph_name,
        ctx.routed_raft.as_ref(),
        &method,
    )
    .await
    {
        return Ok(stale);
    }

    #[cfg(all(feature = "raft", feature = "tsdb"))]
    let (ts_placement_epoch, ts_fencing_token) = ts_placement_fence(ctx.routed_raft.as_ref());
    #[cfg(all(not(feature = "raft"), feature = "tsdb"))]
    let (ts_placement_epoch, ts_fencing_token) = (0, None);

    #[cfg(feature = "knowledge-batch")]
    if matches!(&method, Method::KnowledgeStream { .. }) {
        return Ok(dispatch_op_knowledge_stream(
            KnowledgeStreamCtx {
                state: ctx.state,
                req_id: ctx.req_id,
                graph_name: ctx.graph_name,
                verified_context: ctx.verified_context,
                read_authority: ctx.read_authority,
                verified_actor: ctx.verified_actor,
                core: ctx.core.clone(),
                #[cfg(feature = "security")]
                rls: ctx.rls.clone(),
                #[cfg(feature = "raft")]
                routed_raft: ctx.routed_raft.clone(),
                knowledge_stream_authority: ctx.knowledge_stream_authority.clone(),
            },
            method,
        )
        .await);
    }

    #[cfg(feature = "tsdb")]
    if matches!(
        &method,
        Method::TsAppend { .. }
            | Method::TsRange { .. }
            | Method::TsAsofJoin { .. }
            | Method::TsWindow { .. }
            | Method::TsGapFill { .. }
            | Method::TsEvict { .. }
            | Method::TsDeleteSeries { .. }
            | Method::TsListSeries
            | Method::TsDefineSeries { .. }
            | Method::TsDefineStateSpace { .. }
    ) {
        return Ok(dispatch_op_tsdb_ops(
            ctx.state,
            ctx.req_id,
            ctx.graph_name,
            ctx.verified_context,
            ts_placement_epoch,
            ts_fencing_token,
            method,
        )
        .await);
    }
    Err(Box::new(method))
}

#[allow(unused_variables)]
async fn route_graph_audit_and_modality(
    ctx: GraphOpRouting<'_>,
    method: Method,
) -> Result<Response, Box<Method>> {
    #[cfg(feature = "security")]
    let method = match method {
        Method::AuditReadEvent { seq, chain } => {
            return Ok(dispatch_op_audit_read_event(
                ctx.req_id,
                AuditChainTarget::of(
                    ctx.graph_name,
                    chain,
                    ctx.tenant_scope,
                    ctx.verified_context.tenant(),
                ),
                ctx.persistence.clone(),
                seq,
            )
            .await);
        }
        Method::AuditList {
            chain,
            op,
            request_id,
            after_seq,
            limit,
        } => {
            return Ok(dispatch_op_audit_list(
                ctx.req_id,
                AuditChainTarget::of(
                    ctx.graph_name,
                    chain,
                    ctx.tenant_scope,
                    ctx.verified_context.tenant(),
                ),
                ctx.persistence.clone(),
                (op, request_id, after_seq, limit),
            )
            .await);
        }
        Method::ObserverAppend {
            kind,
            subject,
            state,
            refusal,
            attrs,
        } => {
            return Ok(dispatch_op_observer_append(
                ctx.req_id,
                ctx.verified_context.tenant(),
                ctx.persistence.clone(),
                medulla_protocol_contracts::result_contract::observer::ObserverDraft {
                    kind,
                    subject,
                    outcome: state,
                    refusal,
                    attrs,
                },
            )
            .await);
        }
        Method::ObserverList {
            kinds,
            after_seq,
            limit,
        } => {
            return Ok(dispatch_op_observer_list(
                ctx.req_id,
                ctx.verified_context.tenant(),
                ctx.persistence.clone(),
                (kinds, after_seq, limit),
            )
            .await);
        }
        Method::AuditAppend {
            op,
            surface,
            params_sha256,
            status,
            request_id,
            audit_class,
            subject_iri,
            policy_iri,
            evidence,
        } => {
            let authority =
                match medulla_server_request_context::carrier::CarrierAuthority::from_verified(
                    ctx.verified_context,
                ) {
                    Ok(authority) => authority,
                    Err(error) => return Ok(Response::err(ctx.req_id, error)),
                };
            let status = match medulla_store::redb_store::audit_status::AuditStatus::parse(&status)
            {
                Ok(status) => status,
                Err(error) => {
                    return Ok(Response::err(
                        ctx.req_id,
                        medulla_store::redb_store::audit_error_on_wire(error),
                    ))
                }
            };
            // MEDULLA-IDENTITY-R744: a request acting under an agent-run delegation records the
            // host that signed it beside the principal it acts for, whatever the caller sent.
            let mut evidence = evidence;
            if let Some(host) = authority.acting_host_scope() {
                evidence.insert("acting_host".to_string(), host.to_string());
            } else {
                // The key is the engine's own: a caller never states a host it is not acting as.
                evidence.remove("acting_host");
            }
            let event = medulla_store::redb_store::OperationAuditEvent {
                tenant: authority.tenant_scope().to_string(),
                principal: authority.actor_scope().to_string(),
                op,
                surface,
                params_sha256,
                status,
                request_id,
                audit_class,
                subject_iri,
                policy_iri,
                evidence,
            };
            return Ok(dispatch_op_audit_append(
                ctx.req_id,
                ctx.graph_name,
                ctx.core.clone(),
                ctx.persistence.clone(),
                event,
            )
            .await);
        }
        method => method,
    };
    #[cfg(feature = "security")]
    if matches!(method, Method::AuditVerify) {
        return Ok(dispatch_op_audit_verify(
            ctx.req_id,
            ctx.graph_name,
            ctx.verified_context.tenant(),
            ctx.persistence.clone(),
        )
        .await);
    }

    #[cfg(feature = "security")]
    let method = match method {
        Method::AuditProveInclusion {
            node_id,
            anchor_seq,
        } => {
            return Ok(prove_audit_inclusion(
                ctx.req_id,
                ctx.graph_name,
                ctx.persistence.clone(),
                node_id,
                anchor_seq,
            )
            .await);
        }
        method => method,
    };

    #[cfg(feature = "modality-serving")]
    let method = match method {
        Method::ServedModality { op } => {
            return Ok(apply_served_modality(
                ServedModalityCtx {
                    state: ctx.state,
                    req_id: ctx.req_id,
                    graph_name: ctx.graph_name,
                    caller: ctx.caller,
                    verified_context: ctx.verified_context,
                    tenant_scope: ctx.tenant_scope,
                    gateway_authz_ctx: ctx.gateway_authz_ctx,
                    core: ctx.core.clone(),
                    materialization_manifest: ctx.materialization_manifest.clone(),
                    persistence: ctx.persistence.clone(),
                    #[cfg(feature = "streaming")]
                    cdc: ctx.cdc.clone(),
                    #[cfg(feature = "raft")]
                    routed_raft: ctx.routed_raft.clone(),
                    modality_authority: ctx.modality_authority.clone(),
                },
                op,
            )
            .await);
        }
        method => method,
    };
    Err(Box::new(method))
}

/// Try each post-lock router in the ORIGINAL order — change envelopes, then the
/// native stores, then the authority surfaces. A method none of them owns falls
/// through to the ordinary dispatch pipeline.
pub async fn route_graph_op_method(
    ctx: GraphOpRouting<'_>,
    method: Method,
) -> Result<Response, Box<Method>> {
    let method = match hop(|| route_change_envelope_ops(ctx, method)).await {
        Ok(response) => return Ok(response),
        Err(method) => *method,
    };
    let method = match hop(|| route_native_store_ops(ctx, method)).await {
        Ok(response) => return Ok(response),
        Err(method) => *method,
    };
    hop(|| route_graph_authority_surfaces(ctx, method)).await
}
