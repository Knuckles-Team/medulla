use super::*;

use medulla_handler_graph_operations::graph_ops::commit_gateway_coalescable;
use medulla_server_ops::api::ingest::graph::commit_gateway;

#[derive(Clone, Copy)]
enum Route {
    Coalescable,
    NodeState,
    Memory,
    Bus,
    Scene,
    Trajectory,
    Edges,
    Lifecycle,
    Import,
    #[cfg(any(feature = "shacl", feature = "reasoning"))]
    Policy,
    Analytics,
    FinanceRecords,
    WorkflowRegistry,
    SchemaProjections,
    DomainPack,
    ArgumentMap,
    RetrievalFeedback,
    AssistantProfile,
    NlCorrection,
    HarnessEdit,
    ProcessCompile,
    ProcessModelImport,
    ProcessDocumentImport,
    ProcessModelDeploy,
    IndexHarnessSessionBatch,
    ObservationState,
    MemorySurface,
    Participant,
    ArchitectureExchange,
    Other,
}

#[derive(Clone, Copy)]
enum RouteHandler {
    Core,
    Admin,
    None,
}

fn is_node_state(method: &Method) -> bool {
    is_node_creation(method) || is_node_memory_update(method)
}

fn is_node_creation(method: &Method) -> bool {
    matches!(
        method,
        Method::CreateNodeIfAbsent { .. } | Method::ClaimNext { .. } | Method::Batch { .. }
    )
}

fn is_node_memory_update(method: &Method) -> bool {
    matches!(
        method,
        Method::CreateSummaryNode { .. } | Method::Consolidate { .. } | Method::Reinforce { .. }
    )
}

fn is_memory(method: &Method) -> bool {
    matches!(
        method,
        Method::DecayNode { .. }
            | Method::DecayMemories { .. }
            | Method::EvictBelow { .. }
            | Method::Maintain { .. }
    )
}

/// The served agent bus writes (MEDULLA-DURABLE-KERNEL-R095.1001).
fn is_bus(method: &Method) -> bool {
    matches!(
        method,
        Method::BusRegister { .. }
            | Method::BusHeartbeat { .. }
            | Method::SyncMemorySnapshotStore { .. }
    )
}

fn is_scene(method: &Method) -> bool {
    matches!(
        method,
        Method::AddSceneObject { .. }
            | Method::SetPose { .. }
            | Method::Reparent { .. }
            | Method::StartTrajectory { .. }
    )
}

fn is_trajectory(method: &Method) -> bool {
    matches!(
        method,
        Method::AppendStep { .. }
            | Method::AddEmbedding { .. }
            | Method::DeclareEmbeddingSpace { .. }
    )
}

fn is_edges(method: &Method) -> bool {
    matches!(
        method,
        Method::InvalidateEdge { .. } | Method::SupersedeEdge { .. }
    )
}

fn is_lifecycle(method: &Method) -> bool {
    matches!(
        method,
        Method::ClearGraph | Method::DecaySweep { .. } | Method::TouchNodes { .. }
    )
}

fn is_import(method: &Method) -> bool {
    matches!(
        method,
        Method::FromMsgpack { .. } | Method::Reconcile { .. } | Method::ApplyMutation { .. }
    )
}

#[cfg(any(feature = "shacl", feature = "reasoning"))]
fn is_policy(method: &Method) -> bool {
    #[cfg(feature = "shacl")]
    if matches!(
        method,
        Method::IcvConfigure { .. } | Method::GraphSchema { .. }
    ) {
        return true;
    }
    #[cfg(feature = "reasoning")]
    if matches!(
        method,
        Method::RunDatalogReasoning { .. } | Method::RunTemporalRules { .. }
    ) {
        return true;
    }
    false
}

fn is_analytics(method: &Method) -> bool {
    matches!(
        method,
        Method::PruneByLifecycle { .. }
            | Method::BatchUpdate { .. }
            | Method::ClearLedger
            | Method::ApplyLedger { .. }
            | Method::CompactNodesByType { .. }
    )
}

fn is_finance_record(method: &Method) -> bool {
    matches!(
        method,
        Method::FinanceRecordPut { .. }
            | Method::FinanceAlertRaise { .. }
            | Method::FinanceFactorRecord { .. }
            | Method::FinanceReceiptTransition { .. }
            | Method::FinanceOrderStage { .. }
            | Method::FinanceOrderPromote { .. }
    )
}

fn is_workflow_registry(method: &Method) -> bool {
    matches!(method, Method::WorkflowRegistry { .. })
}

fn is_schema_projections(method: &Method) -> bool {
    matches!(method, Method::SchemaProjections { .. })
}

fn is_assistant_profile(method: &Method) -> bool {
    matches!(method, Method::AssistantProfile { op } if op.is_mutation())
}

fn is_nl_correction(method: &Method) -> bool {
    matches!(method, Method::NlQueryCorrect { .. })
}

fn is_architecture_exchange(method: &Method) -> bool {
    matches!(method, Method::ArchitectureModelImport { .. })
}

fn is_process_compile(method: &Method) -> bool {
    matches!(method, Method::ProcessCompile { .. })
}

fn is_process_model_import(method: &Method) -> bool {
    matches!(method, Method::ProcessModelImport { .. })
}

fn is_process_document_import(method: &Method) -> bool {
    matches!(method, Method::ProcessDocumentImport { .. })
}

fn is_index_harness_session_batch(method: &Method) -> bool {
    matches!(method, Method::IndexHarnessSessionBatch { .. })
}

fn is_process_model_deploy(method: &Method) -> bool {
    matches!(method, Method::ProcessModelDeploy { .. })
}

fn is_harness_edit(method: &Method) -> bool {
    matches!(method, Method::HarnessEdit { op } if op.is_mutation())
}

fn is_observation_state(method: &Method) -> bool {
    matches!(method, Method::ObservationState { op } if op.is_mutation())
}

fn is_memory_surface(method: &Method) -> bool {
    matches!(method, Method::MemoryRemember { .. })
}

fn is_domain_pack(method: &Method) -> bool {
    matches!(method, Method::DomainPack { .. })
}
fn is_retrieval_feedback(method: &Method) -> bool {
    matches!(method, Method::RetrievalFeedbackRecord { .. })
}
fn is_participant(method: &Method) -> bool {
    matches!(method, Method::Participant { .. })
}
fn is_argument_map(method: &Method) -> bool {
    matches!(method, Method::ArgumentMapPut { .. })
}

/// A predicate selecting the methods one gateway route owns.
type RouteMatcher = fn(&Method) -> bool;

const ROUTE_MATCHERS: &[(RouteMatcher, Route)] = &[
    (
        medulla_server_mutation::mutation::is_coalescable_structural_write,
        Route::Coalescable,
    ),
    (is_node_state, Route::NodeState),
    (is_memory, Route::Memory),
    (is_bus, Route::Bus),
    (is_scene, Route::Scene),
    (is_trajectory, Route::Trajectory),
    (is_edges, Route::Edges),
    (is_lifecycle, Route::Lifecycle),
    (is_import, Route::Import),
    #[cfg(any(feature = "shacl", feature = "reasoning"))]
    (is_policy, Route::Policy),
    (is_analytics, Route::Analytics),
    (is_finance_record, Route::FinanceRecords),
    (is_workflow_registry, Route::WorkflowRegistry),
    (is_schema_projections, Route::SchemaProjections),
    (is_domain_pack, Route::DomainPack),
    (is_argument_map, Route::ArgumentMap),
    (is_retrieval_feedback, Route::RetrievalFeedback),
    (is_assistant_profile, Route::AssistantProfile),
    (is_nl_correction, Route::NlCorrection),
    (is_harness_edit, Route::HarnessEdit),
    (is_process_compile, Route::ProcessCompile),
    (is_process_model_import, Route::ProcessModelImport),
    (is_process_document_import, Route::ProcessDocumentImport),
    (is_process_model_deploy, Route::ProcessModelDeploy),
    (
        is_index_harness_session_batch,
        Route::IndexHarnessSessionBatch,
    ),
    (is_observation_state, Route::ObservationState),
    (is_memory_surface, Route::MemorySurface),
    (is_participant, Route::Participant),
    (is_architecture_exchange, Route::ArchitectureExchange),
];

fn route_for(method: &Method) -> Route {
    ROUTE_MATCHERS
        .iter()
        .find_map(|(matcher, route)| matcher(method).then_some(*route))
        .unwrap_or(Route::Other)
}

fn route_handler(route: Route) -> RouteHandler {
    match route {
        Route::Coalescable
        | Route::NodeState
        | Route::Memory
        | Route::Bus
        | Route::Scene
        | Route::Trajectory => RouteHandler::Core,
        Route::Edges
        | Route::Lifecycle
        | Route::Import
        | Route::Analytics
        | Route::ArgumentMap
        | Route::RetrievalFeedback
        | Route::AssistantProfile
        | Route::NlCorrection
        | Route::HarnessEdit
        | Route::ProcessCompile
        | Route::ProcessModelImport
        | Route::ProcessDocumentImport
        | Route::ProcessModelDeploy
        | Route::IndexHarnessSessionBatch
        | Route::ObservationState
        | Route::MemorySurface
        | Route::Participant
        | Route::ArchitectureExchange
        | Route::FinanceRecords
        | Route::WorkflowRegistry
        | Route::SchemaProjections
        | Route::DomainPack => RouteHandler::Admin,
        #[cfg(any(feature = "shacl", feature = "reasoning"))]
        Route::Policy => RouteHandler::Admin,
        Route::Other => RouteHandler::None,
    }
}

fn engine_now_ms() -> u64 {
    medulla_kernel::kernel::dispatch_support::authoritative_now_ms()
}

pub async fn try_handle(
    state: &Arc<RwLock<ServerState>>,
    tenant_id: &str,
    ctx: &MutationCtx<'_>,
    plan: &MutationPlan,
    method: &Method,
    known_digests: &std::collections::BTreeSet<String>,
) -> Option<Response> {
    // MEDULLA-DURABLE-KERNEL-R078, R078.1: the engine clock assigns transaction time before
    // the method is logged, so replay reads the logged value.
    let stamped = match medulla_server_api::mutation_apply::stamp_transaction_time(
        ctx.core,
        method,
        engine_now_ms(),
    ) {
        Ok(stamped) => stamped,
        Err(refusal) => return Some(Response::err(ctx.req_id, refusal)),
    };
    let method = stamped.as_ref().unwrap_or(method);
    let route = route_for(method);
    match route_handler(route) {
        RouteHandler::Core => try_handle_core(tenant_id, ctx, plan, method, route).await,
        RouteHandler::Admin => {
            try_handle_admin(state, tenant_id, ctx, plan, method, route, known_digests).await
        }
        RouteHandler::None => None,
    }
}

async fn try_handle_core(
    tenant_id: &str,
    ctx: &MutationCtx<'_>,
    plan: &MutationPlan,
    method: &Method,
    route: Route,
) -> Option<Response> {
    match route {
        Route::Coalescable => try_handle_coalescable(ctx, plan, method).await,
        Route::NodeState => try_handle_node_state(ctx, plan, method).await,
        Route::Memory => try_handle_memory(ctx, plan, method).await,
        Route::Bus => try_handle_bus(tenant_id, ctx, plan, method).await,
        Route::Scene => try_handle_scene(ctx, plan, method).await,
        Route::Trajectory => try_handle_trajectory(ctx, plan, method).await,
        _ => None,
    }
}

async fn try_handle_admin(
    state: &Arc<RwLock<ServerState>>,
    tenant_id: &str,
    ctx: &MutationCtx<'_>,
    plan: &MutationPlan,
    method: &Method,
    route: Route,
    known_digests: &std::collections::BTreeSet<String>,
) -> Option<Response> {
    // Only the policy route (shacl/reasoning builds) reads the state; the
    // finance record route reads the tenant.
    #[cfg(not(any(feature = "shacl", feature = "reasoning")))]
    let _ = state;
    match route {
        Route::Edges => try_handle_edges(ctx, plan, method).await,
        Route::Lifecycle => try_handle_lifecycle(ctx, plan, method).await,
        Route::Import => try_handle_import(ctx, plan, method).await,
        #[cfg(any(feature = "shacl", feature = "reasoning"))]
        Route::Policy => try_handle_policy(state, tenant_id, ctx, plan, method).await,
        Route::Analytics => try_handle_analytics(ctx, plan, method).await,
        Route::FinanceRecords => {
            super::finance_records::handle_record(state, ctx, tenant_id, method).await
        }
        Route::WorkflowRegistry => {
            super::workflow_registry::handle_workflow_register(ctx, tenant_id, method).await
        }
        Route::ArgumentMap => {
            medulla_handler_graph_operations::graph_ops::argument_map::handle_put(ctx, tenant_id, method).await
        }
        Route::RetrievalFeedback => {
            medulla_handler_graph_operations::graph_ops::retrieval_feedback::handle_record(
                ctx, tenant_id, method,
            )
            .await
        }
        Route::ProcessCompile => {
            medulla_handler_graph_operations::graph_ops::process_compile::handle_process_compile(
                ctx, tenant_id, method,
            )
            .await
        }
        Route::ProcessModelImport => {
            medulla_handler_graph_operations::graph_ops::process_compile::handle_process_model_import(
                ctx, tenant_id, method,
            )
            .await
        }
        Route::ProcessDocumentImport => {
            super::process_document::handle_process_document_import(ctx, tenant_id, method).await
        }
        Route::ProcessModelDeploy => {
            super::process_document::handle_process_model_deploy(ctx, tenant_id, method).await
        }
        Route::IndexHarnessSessionBatch => {
            medulla_handler_graph_operations::graph_ops::harness_session::handle_index_harness_session_batch(
                ctx, tenant_id, method,
            )
            .await
        }
        Route::HarnessEdit => super::harness_edit::handle_mutation(ctx, tenant_id, method).await,
        Route::ObservationState => {
            super::observation_state::handle_put(ctx, tenant_id, method).await
        }
        Route::MemorySurface => {
            super::memory_surface::handle_remember(ctx, tenant_id, method, known_digests).await
        }
        Route::AssistantProfile => {
            medulla_handler_graph_operations::graph_ops::assistant_profile::handle_put(ctx, tenant_id, method)
                .await
        }
        Route::NlCorrection => super::nl_correction::handle_correct(ctx, tenant_id, method).await,
        Route::Participant => super::participant_surface::handle(ctx, tenant_id, method).await,
        Route::ArchitectureExchange => {
            medulla_handler_graph_operations::graph_ops::architecture_exchange::handle_import(
                ctx, tenant_id, method,
            )
            .await
        }
        Route::SchemaProjections => super::schema_boundary::handle_boundary_put(ctx, method).await,
        Route::DomainPack => {
            medulla_handler_graph_operations::graph_ops::domain_pack::handle_run(ctx, method).await
        }
        _ => None,
    }
}

async fn try_handle_coalescable(
    ctx: &MutationCtx<'_>,
    plan: &MutationPlan,
    method: &Method,
) -> Option<Response> {
    if !matches!(
        method,
        Method::AddNode { .. }
            | Method::RemoveNode { .. }
            | Method::AddEdge { .. }
            | Method::RemoveEdge { .. }
            | Method::CompareAndSetNodeFields { .. }
    ) {
        return None;
    }
    let owned_method = method.clone();
    Some(
        commit_gateway_coalescable(ctx, plan, method, move |core| {
            mutation::apply_coalescable_write(core, &owned_method)
        })
        .await,
    )
}

async fn try_handle_node_state(
    ctx: &MutationCtx<'_>,
    plan: &MutationPlan,
    method: &Method,
) -> Option<Response> {
    let response = match method {
        Method::CreateNodeIfAbsent {
            node_id,
            properties_msgpack,
        } => {
            // MEDULLA-FINANCE-PRIMITIVES-R011.4, R011.5: a receipt is admitted in its initial
            // state with the tenant scope stamped; the stamped write is what is logged.
            let stamped = match super::finance_receipts::admit_create(ctx.tenant_scope, method) {
                Some(Err(refusal)) => return Some(Response::err(ctx.req_id, refusal)),
                Some(Ok(write)) => Some(write),
                None => None,
            };
            let (method, node_id, properties_msgpack) = match &stamped {
                Some(Method::CreateNodeIfAbsent {
                    node_id,
                    properties_msgpack,
                }) => (
                    stamped.as_ref().unwrap_or(method),
                    node_id.clone(),
                    properties_msgpack.clone(),
                ),
                _ => (method, node_id.clone(), properties_msgpack.clone()),
            };
            commit_gateway(ctx, plan, method, move |core| {
                Ok(ResultPayload::Bool(
                    core.create_node_if_absent(node_id, properties_msgpack),
                ))
            })
            .await
        }
        Method::CreateSummaryNode {
            level,
            child_ids,
            props_msgpack,
        } => {
            let (level, child_ids, props_msgpack) =
                (*level, child_ids.clone(), props_msgpack.clone());
            commit_gateway(ctx, plan, method, move |core| {
                let props =
                    medulla_handler_graph_operations::graph_ops::gateway_graph::decode_json_object(
                        &props_msgpack,
                    );
                let id = core.create_summary_node(level, &child_ids, props);
                Ok(ResultPayload::String(id))
            })
            .await
        }
        Method::Consolidate {
            episodic_ids,
            semantic_props_msgpack,
            ..
        } => {
            let (episodic_ids, semantic_props_msgpack) =
                (episodic_ids.clone(), semantic_props_msgpack.clone());
            // MEDULLA-DECISION-ENGINE-R651.7: a promotion group below the support
            // threshold is refused before the commit writes anything.
            if let Some(refusal) = super::memory_surface::promotion_support_refusal(
                &episodic_ids,
                &medulla_handler_graph_operations::graph_ops::gateway_graph::decode_json_object(
                    &semantic_props_msgpack,
                ),
            ) {
                return Some(Response::err(ctx.req_id, refusal));
            }
            let method = super::memory_surface::private_consolidation(method);
            let Method::Consolidate {
                semantic_props_msgpack,
                ..
            } = method.clone()
            else {
                return None;
            };
            commit_gateway(ctx, plan, &method, move |core| {
                let props =
                    medulla_handler_graph_operations::graph_ops::gateway_graph::decode_json_object(
                        &semantic_props_msgpack,
                    );
                let id = core.consolidate(&episodic_ids, props);
                Ok(ResultPayload::String(id))
            })
            .await
        }
        Method::Reinforce {
            node_id,
            now_ms,
            weight,
        } => {
            let (node_id, now_ms, weight) = (node_id.clone(), *now_ms, *weight);
            commit_gateway(ctx, plan, method, move |core| {
                let existed = core.reinforce(&node_id, now_ms, weight);
                Ok(ResultPayload::Bool(existed))
            })
            .await
        }
        Method::ClaimNext {
            label,
            updates_msgpack,
        } => {
            let (label, updates_msgpack) = (label.clone(), updates_msgpack.clone());
            commit_gateway(ctx, plan, method, move |core| {
                medulla_handler_graph_operations::graph_ops::gateway_graph::apply_claim_next(
                    core,
                    &label,
                    &updates_msgpack,
                )
            })
            .await
        }
        Method::Batch { operations } => {
            // MEDULLA-DURABLE-KERNEL-R871: refused whole before any operation runs.
            let max_operations = usize::try_from(
                medulla_server_request_context::knob_config::knobs().batch_max_operations,
            )
            .unwrap_or(usize::MAX);
            if let Err(refusal) =
                medulla_core::batch_apply::validate_batch(operations, max_operations)
            {
                return Some(Response::err(ctx.req_id, refusal.message()));
            }
            let operations = operations.clone();
            commit_gateway(ctx, plan, method, move |core| {
                medulla_handler_graph_operations::graph_ops::gateway_graph::apply_batch(
                    core,
                    &operations,
                )
            })
            .await
        }
        _ => return None,
    };
    Some(response)
}

async fn try_handle_bus(
    tenant_id: &str,
    ctx: &MutationCtx<'_>,
    plan: &MutationPlan,
    method: &Method,
) -> Option<Response> {
    use crate::graph_ops::bus;
    let response = match method {
        Method::BusRegister {
            participant,
            principal,
        } => bus::register(ctx, plan, tenant_id, participant, principal).await,
        Method::SyncMemorySnapshotStore { .. } => {
            super::memory_snapshot::sync(ctx, plan, method).await
        }
        Method::BusHeartbeat {
            session_ref,
            now_ms,
            principal,
        } => bus::heartbeat(ctx, plan, tenant_id, session_ref, *now_ms, principal).await,
        _ => return None,
    };
    Some(response)
}

async fn try_handle_memory(
    ctx: &MutationCtx<'_>,
    plan: &MutationPlan,
    method: &Method,
) -> Option<Response> {
    let response = match method {
        Method::DecayNode {
            node_id,
            now_ms,
            half_life_ms,
        } => {
            let (node_id, now_ms, half_life_ms) = (node_id.clone(), *now_ms, *half_life_ms);
            commit_gateway(ctx, plan, method, move |core| {
                let acted = core.decay_node(&node_id, now_ms, half_life_ms);
                Ok(ResultPayload::Bool(acted))
            })
            .await
        }
        Method::DecayMemories {
            now_ms,
            half_life_ms,
            ids,
        } => {
            let (now_ms, half_life_ms, ids) = (*now_ms, *half_life_ms, ids.clone());
            commit_gateway(ctx, plan, method, move |core| {
                let n = core.decay_memories(now_ms, half_life_ms, &ids);
                Ok(ResultPayload::Count(n as u64))
            })
            .await
        }
        Method::EvictBelow {
            ids,
            threshold,
            delete,
        } => {
            let (ids, threshold, delete) = (ids.clone(), *threshold, *delete);
            commit_gateway(ctx, plan, method, move |core| {
                let out = core.evict_below(&ids, threshold, delete);
                ResultPayload::of::<medulla_protocol_contracts::result_contract::graph::EvictBelow>(
                    out,
                )
            })
            .await
        }
        Method::Maintain {
            ids,
            now_ms,
            half_life_ms,
            evict_threshold,
            delete,
        } => {
            let (ids, now_ms, half_life_ms, evict_threshold, delete) = (
                ids.clone(),
                *now_ms,
                *half_life_ms,
                *evict_threshold,
                *delete,
            );
            commit_gateway(ctx, plan, method, move |core| {
                let out = core.maintain(&ids, now_ms, half_life_ms, evict_threshold, delete);
                ResultPayload::of::<medulla_protocol_contracts::result_contract::graph::Maintain>(
                    out,
                )
            })
            .await
        }
        _ => return None,
    };
    Some(response)
}

async fn try_handle_scene(
    ctx: &MutationCtx<'_>,
    plan: &MutationPlan,
    method: &Method,
) -> Option<Response> {
    let response = match method {
        Method::AddSceneObject {
            pose_msgpack,
            parent,
        } => {
            let (pose_msgpack, parent) = (pose_msgpack.clone(), parent.clone());
            commit_gateway(ctx, plan, method, move |core| {
                medulla_handler_graph_operations::graph_ops::gateway_graph::apply_add_scene_object(
                    core,
                    &pose_msgpack,
                    parent.as_deref(),
                )
            })
            .await
        }
        Method::SetPose {
            node_id,
            pose_msgpack,
        } => {
            let (node_id, pose_msgpack) = (node_id.clone(), pose_msgpack.clone());
            commit_gateway(ctx, plan, method, move |core| {
                medulla_handler_graph_operations::graph_ops::gateway_graph::apply_set_pose(
                    core,
                    &node_id,
                    &pose_msgpack,
                )
            })
            .await
        }
        Method::Reparent {
            node_id,
            new_parent,
        } => {
            let (node_id, new_parent) = (node_id.clone(), new_parent.clone());
            commit_gateway(ctx, plan, method, move |core| {
                let ok = core.reparent(&node_id, new_parent.as_deref());
                Ok(ResultPayload::Bool(ok))
            })
            .await
        }
        Method::StartTrajectory { props_msgpack } => {
            let props_msgpack = props_msgpack.clone();
            commit_gateway(ctx, plan, method, move |core| {
                let props =
                    medulla_handler_graph_operations::graph_ops::gateway_graph::decode_json_object(
                        &props_msgpack,
                    );
                let id = core.start_trajectory(props);
                Ok(ResultPayload::String(id))
            })
            .await
        }
        _ => return None,
    };
    Some(response)
}

async fn try_handle_trajectory(
    ctx: &MutationCtx<'_>,
    plan: &MutationPlan,
    method: &Method,
) -> Option<Response> {
    let response = match method {
        Method::AppendStep {
            traj_id,
            action_msgpack,
            reward,
            state_ref,
            next_state_ref,
            t,
        } => {
            let (traj_id, action_msgpack, reward, state_ref, next_state_ref, t) = (
                traj_id.clone(),
                action_msgpack.clone(),
                *reward,
                state_ref.clone(),
                next_state_ref.clone(),
                *t,
            );
            commit_gateway(ctx, plan, method, move |core| {
                let action = medulla_types::msgpack::decode_property_value(&action_msgpack)
                    .unwrap_or(serde_json::Value::Null);
                let step_id = core.append_step(
                    &traj_id,
                    action,
                    reward,
                    state_ref.as_deref(),
                    next_state_ref.as_deref(),
                    t,
                );
                ResultPayload::of::<medulla_protocol_contracts::result_contract::graph::AppendStep>(
                    step_id,
                )
            })
            .await
        }
        Method::AddEmbedding { node_id, embedding } => {
            let (node_id, embedding) = (node_id.clone(), embedding.clone());
            let scope =
                medulla_handler_graph_operations::graph_ops::gateway_graph::EmbeddingWriteScope {
                    tenant: ctx.tenant_scope.to_string(),
                    graph: ctx.graph_name.to_string(),
                    shard: ctx.persistence.map_or(0, |p| {
                        p.shard_of(&medulla_kernel::persist::sanitize(ctx.graph_name))
                    }) as u32,
                };
            commit_gateway(ctx, plan, method, move |core| {
                medulla_handler_graph_operations::graph_ops::gateway_graph::apply_add_embedding(
                    core, node_id, embedding, &scope,
                )
            })
            .await
        }
        Method::DeclareEmbeddingSpace { .. } => {
            let declared = method.clone();
            commit_gateway(ctx, plan, method, move |core| {
                medulla_handler_graph_operations::graph_ops::gateway_graph::apply_declare_embedding_space(
                    core, &declared,
                )
            })
            .await
        }
        _ => return None,
    };
    Some(response)
}

async fn try_handle_edges(
    ctx: &MutationCtx<'_>,
    plan: &MutationPlan,
    method: &Method,
) -> Option<Response> {
    let response = match method {
        Method::InvalidateEdge {
            source_id,
            target_id,
            relationship,
            invalid_at,
            tx_now,
        } => {
            let (source_id, target_id, relationship, invalid_at, tx_now) = (
                source_id.clone(),
                target_id.clone(),
                relationship.clone(),
                *invalid_at,
                *tx_now,
            );
            commit_gateway(ctx, plan, method, move |core| {
                core.check_invalidation_interval(
                    &source_id,
                    &target_id,
                    &relationship,
                    invalid_at,
                )?;
                let n =
                    core.invalidate_edge(&source_id, &target_id, &relationship, invalid_at, tx_now);
                Ok(ResultPayload::Count(n as u64))
            })
            .await
        }
        Method::SupersedeEdge {
            source_id,
            target_id,
            properties_msgpack,
            prior_source,
            prior_target,
            prior_relationship,
            valid_at,
            tx_now,
        } => {
            let input =
                medulla_handler_graph_operations::graph_ops::gateway_graph::SupersedeEdgeInput {
                    source_id: source_id.clone(),
                    target_id: target_id.clone(),
                    properties_msgpack: properties_msgpack.clone(),
                    prior_source: prior_source.clone(),
                    prior_target: prior_target.clone(),
                    prior_relationship: prior_relationship.clone(),
                    valid_at: *valid_at,
                    tx_now: *tx_now,
                };
            commit_gateway(ctx, plan, method, move |core| {
                medulla_handler_graph_operations::graph_ops::gateway_graph::apply_supersede_edge(
                    core, input,
                )
            })
            .await
        }
        _ => return None,
    };
    Some(response)
}

async fn try_handle_lifecycle(
    ctx: &MutationCtx<'_>,
    plan: &MutationPlan,
    method: &Method,
) -> Option<Response> {
    let response = match method {
        Method::ClearGraph => {
            commit_gateway(ctx, plan, method, move |core| {
                // The durable rows are gone before this runs, so the empty graph is complete.
                core.note_reload(core.clear_noting());
                Ok(ResultPayload::String("ok".to_string()))
            })
            .await
        }
        Method::DecaySweep {
            half_life_secs,
            floor,
            prune,
        } => {
            let (half_life_secs, floor, prune) = (*half_life_secs, *floor, *prune);
            commit_gateway(ctx, plan, method, move |core| {
                let now = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap_or_default()
                    .as_secs();
                let stats = core.decay_sweep(now, half_life_secs, floor, prune);
                ResultPayload::of::<medulla_protocol_contracts::result_contract::graph::DecaySweep>(
                    stats,
                )
            })
            .await
        }
        Method::TouchNodes { node_ids } => {
            let node_ids = node_ids.clone();
            commit_gateway(ctx, plan, method, move |core| {
                let now = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap_or_default()
                    .as_secs();
                let touched = core.touch_nodes(&node_ids, now);
                Ok(ResultPayload::Count(touched as u64))
            })
            .await
        }
        _ => return None,
    };
    Some(response)
}

async fn try_handle_import(
    ctx: &MutationCtx<'_>,
    plan: &MutationPlan,
    method: &Method,
) -> Option<Response> {
    let response = match method {
        Method::FromMsgpack { msgpack } => {
            let msgpack = msgpack.clone();
            commit_gateway(ctx, plan, method, move |core| {
                core.from_msgpack(&msgpack)
                    .map(|()| {
                        ResultPayload::scalar::<
                            medulla_protocol_types::result_contract::storage::FromMsgpack,
                        >("ok".to_string())
                    })
                    .map_err(|e| e.to_string())
            })
            .await
        }
        Method::Reconcile { msgpack, .. } => {
            let msgpack = msgpack.clone();
            commit_gateway(ctx, plan, method, move |core| {
                core.from_msgpack(&msgpack)
                    .map(|()| ResultPayload::String("reconciled".to_string()))
                    .map_err(|e| e.to_string())
            })
            .await
        }
        Method::ApplyMutation {
            event_type, query, ..
        } => {
            let (event_type, query) = (event_type.clone(), query.clone());
            commit_gateway(ctx, plan, method, move |core| {
                medulla_handler_graph_operations::graph_ops::gateway_graph::apply_apply_mutation(
                    core, event_type, query,
                )
            })
            .await
        }
        _ => return None,
    };
    Some(response)
}

#[cfg(any(feature = "shacl", feature = "reasoning"))]
async fn try_handle_policy(
    state: &Arc<RwLock<ServerState>>,
    tenant_id: &str,
    ctx: &MutationCtx<'_>,
    plan: &MutationPlan,
    method: &Method,
) -> Option<Response> {
    let response = match method {
        #[cfg(feature = "shacl")]
        Method::IcvConfigure {
            graph,
            mode,
            shapes,
            inferences,
        } => {
            let (graph, mode, shapes, inferences) =
                (graph.clone(), mode.clone(), shapes.clone(), *inferences);
            let request_graph = ctx.graph_name.to_string();
            commit_gateway(ctx, plan, method, move |core| {
                medulla_server_batch_compile::icv_guard::configure_policy(
                    core,
                    &request_graph,
                    graph.as_deref(),
                    &mode,
                    inferences,
                    &shapes,
                )
                .map(|()| ResultPayload::Bool(true))
            })
            .await
        }
        #[cfg(feature = "shacl")]
        Method::GraphSchema { op } => match medulla_server_ops::api::admin::admin_seam(state).await
        {
            Some(admin) => {
                admin
                    .graph_schema_gateway(state, tenant_id, ctx, plan, method, op)
                    .await
            }
            None => medulla_protocol_contracts::support_04::Response::err(
                ctx.req_id,
                "GraphSchema handler is not installed".to_string(),
            ),
        },
        _ => return try_handle_reasoning_policy(ctx, plan, method).await,
    };
    Some(response)
}

/// The reasoning half of the policy route: rule programs, which are governed
/// by a different subsystem from the SHACL shapes and schema sources above and
/// share nothing with them but the commit gateway.
#[cfg(any(feature = "shacl", feature = "reasoning"))]
async fn try_handle_reasoning_policy(
    ctx: &MutationCtx<'_>,
    plan: &MutationPlan,
    method: &Method,
) -> Option<Response> {
    let response = match method {
        #[cfg(feature = "reasoning")]
        Method::RunDatalogReasoning {
            subclass_relations,
            subproperty_relations,
            symmetric_properties,
            transitive_properties,
            inverse_properties,
            domain_rules,
            range_rules,
            property_chains,
        } => {
            let input =
                medulla_handler_graph_operations::graph_ops::gateway_graph::DatalogReasoningInput {
                    schema_digests: Vec::new(),
                    subclass_relations: subclass_relations.clone(),
                    subproperty_relations: subproperty_relations.clone(),
                    symmetric_properties: symmetric_properties.clone(),
                    transitive_properties: transitive_properties.clone(),
                    inverse_properties: inverse_properties.clone(),
                    domain_rules: domain_rules.clone(),
                    range_rules: range_rules.clone(),
                    property_chains: property_chains
                        .iter()
                        .map(|(first, second, sup)| {
                            (vec![first.clone(), second.clone()], sup.clone())
                        })
                        .collect(),
                };
            commit_gateway(ctx, plan, method, move |core| {
                medulla_handler_graph_operations::graph_ops::gateway_graph::apply_run_datalog_reasoning(
                    core, input,
                )
            })
            .await
        }
        // MEDULLA-FEDERATED-QUERY-R006.1: the derived-fact write needs graph write
        // access on the request graph; the check runs before the commit so a
        // refused caller changes nothing.
        #[cfg(feature = "reasoning")]
        Method::RunTemporalRules { text } => {
            let text = text.clone();
            let may_write_derived = check_graph_access(
                ctx.isolation,
                ctx.caller,
                ctx.graph_name,
                ctx.graph_type,
                ctx.owner,
                ctx.importing,
                AccessLevel::Write,
            )
            .is_ok();
            commit_gateway(ctx, plan, method, move |core| {
                medulla_handler_graph_operations::graph_ops::gateway_graph::apply_run_temporal_rules(
                    core,
                    &text,
                    may_write_derived,
                )
            })
            .await
        }
        _ => return None,
    };
    Some(response)
}

async fn try_handle_analytics(
    ctx: &MutationCtx<'_>,
    plan: &MutationPlan,
    method: &Method,
) -> Option<Response> {
    let response = match method {
        Method::PruneByLifecycle {
            max_age_secs,
            min_score,
        } => {
            let (max_age_secs, min_score) = (*max_age_secs, *min_score);
            commit_gateway(ctx, plan, method, move |core| {
                let stats = medulla_graph_algos::algorithms::prune_by_lifecycle(
                    core,
                    max_age_secs,
                    min_score,
                );
                ResultPayload::of::<
                    medulla_protocol_contracts::result_contract::graph::PruneByLifecycle,
                >(stats)
            })
            .await
        }
        Method::BatchUpdate { operations_msgpack } => {
            let operations_msgpack = operations_msgpack.clone();
            commit_gateway(ctx, plan, method, move |core| {
                medulla_handler_graph_operations::graph_ops::gateway_graph::apply_batch_update(
                    core,
                    &operations_msgpack,
                )
            })
            .await
        }
        Method::ClearLedger => {
            commit_gateway(ctx, plan, method, move |core| {
                core.clear_ledger();
                Ok(ResultPayload::scalar::<
                    medulla_protocol_types::result_contract::storage::ClearLedger,
                >("ok".to_string()))
            })
            .await
        }
        Method::ApplyLedger { transactions } => {
            let transactions = transactions.clone();
            commit_gateway(ctx, plan, method, move |core| {
                core.apply_ledger(transactions).map(|()| {
                    ResultPayload::scalar::<
                        medulla_protocol_types::result_contract::storage::ApplyLedger,
                    >("ok".to_string())
                })
            })
            .await
        }
        Method::CompactNodesByType {
            node_type,
            threshold,
        } => {
            let (node_type, threshold) = (node_type.clone(), *threshold);
            commit_gateway(ctx, plan, method, move |core| {
                let removed = core.compact_nodes_by_type(&node_type, threshold);
                ResultPayload::of::<
                    medulla_protocol_contracts::result_contract::graph::CompactNodesByType,
                >(medulla_types::types::CompactNodesResult {
                    removed_nodes: removed,
                })
            })
            .await
        }
        _ => return None,
    };
    Some(response)
}
