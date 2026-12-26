//! Self-routing control-plane dispatch groups.

use super::*;

/// Cluster and shard administration: reshard/catalog/rebalance/backup/restore,
/// the placement catalog, Raft membership, cluster topology discovery and the
/// fleet server registry. All self-routing and cluster-wide, never graph-scoped.
///
/// Hands a method it does not own back as `ControlFlow::Continue`.
pub async fn dispatch_cluster_admin_methods(
    ctx: DispatchCtx<'_>,
    method: Method,
) -> ControlFlow<Response, Method> {
    #[allow(unused_variables)]
    let DispatchCtx {
        state,
        req,
        verified_context,
        ..
    } = ctx;
    ControlFlow::Break(match method {

        // ── M3 catalog-driven resharding admin (CONCEPT:MEDULLA-KG.backend.m3-admin-dispatch) ──────
        // The wire surface that drives online resharding (MEDULLA-032), the tenant catalog
        // (MEDULLA-031) and the rebalance planner (MEDULLA-035) + its execution (MEDULLA-039). All
        // self-routing service-level ops handled here (not the per-graph chain), so they
        // reach the concrete redb backend via `as_redb`. A non-redb build returns a clean
        // "not available" error from the handler.
                method @ (Method::Reshard { .. }
        | Method::CatalogAssign { .. }
        | Method::CatalogReassign { .. }
        | Method::CatalogRemove { .. }
        | Method::CatalogList
        | Method::RebalancePlan { .. }
        | Method::RebalanceExecute { .. }
        // ── Online backup / restore + PITR (CONCEPT:MEDULLA-KG.sharding.reshard-on-restore) ──────────
        // Routed through the SAME admin handler: self-routing service-level DR ops that
        // reach the concrete redb backend via `as_redb`. Non-redb builds return a clean
        // "not available" error from the handler.
        | Method::Backup { .. }
        | Method::Restore { .. }
        | Method::ReleaseHold { .. }
        // MEDULLA-CONTRACT-R054, MEDULLA-OBSERVE-R006.1, MEDULLA-OBSERVE-R010.1: the served contract
        // read, the runtime introspection and the on-demand profile answer through the same admin seam.
        | Method::DescribeContract { .. }
        | Method::Introspect { .. }
        | Method::Profile { .. }) => dispatch_cluster_admin_methods_arm_0(ctx, method).await,

        // ── Placement-catalog wire RPC (CONCEPT:MEDULLA-KG.sharding.placement-route-rpc, DIST-P2-4) ──
        // Self-routing, NOT graph-scoped (the catalog is cluster-wide, like the M3 admin
        // block above) — exposes the DIST-P2-1 `PlacementCatalog` over the wire so an
        // external caller (`medulla.client`'s `placement` namespace, AU's
        // `placement_catalog.py`) can consume it instead of guessing independently. A
        // A single-node engine returns an authoritative unplaced route. A configured
        // Raft node without MultiRaft is an invalid cluster and fails closed.
        // The admin mutation (CONCEPT:MEDULLA-KG.sharding.placement-catalog-admin-rpc, DIST-P2-5) is
        // routed through the SAME handler, self-routing exactly like the M3 admin
        // block above -- see `medulla_handler_graph::placement::try_handle`'s per-variant arms.
                method @ (Method::PlacementRoute { .. } | Method::PlacementAdmin { .. }) => dispatch_cluster_admin_methods_arm_1(ctx, method).await,

        // ── Raft cluster membership admin (CONCEPT:MEDULLA-KG.storage.kg-kg-2 — cluster_deployment.md §5
        // item 2) ── Self-routing, NOT graph-scoped (cluster-wide, like the M3 admin
        // block above): attaches/promotes a node against `MultiRaft` directly. Gated
        // `admin:cluster` by the SAME scope+admin enforcement every other admin-tier
        // method goes through above (`medulla_capabilities::policy`), not a second check
        // here.
                method @ (Method::RaftAddLearner { .. } | Method::RaftChangeMembership { .. }) => dispatch_cluster_admin_methods_arm_2(ctx, method).await,

        // ── Cluster topology discovery (CONCEPT:MEDULLA-KG.sharding.cluster-topology, ADR-1 / W1.1) ──
        // Self-routing, NOT graph-scoped (cluster-wide, like the raft-admin block
        // above): `ClusterMembers` answers from ANY node's local `NodeInfoStore` +
        // live `MultiRaft` membership (no leader redirect, unlike `PlacementRoute` —
        // ADR-1's client resolves via any healthy seed). Node self-reports use a
        // typed internal Raft command and never enter public dispatch.
                method @ Method::ClusterMembers => dispatch_cluster_admin_methods_arm_3(ctx, method).await,

        // ── Fleet server registry (CONCEPT:MEDULLA-KG.sharding.server-registry, W2.5) ──────
        // Self-routing, like `ClusterMembers` above, but for the
        // OPPOSITE reason: those are cluster-wide and NOT graph nodes, while this
        // owns REAL `:Server` graph nodes in `__commons__` -- self-routes here
        // (rather than resolving `req.graph`) because both registration and the
        // typed live-list read are fleet-wide singleton concepts, never
        // request-graph-scoped. RegisterServer translates into AddNode;
        // ListRegisteredServers forces __commons__ and applies its verified
        // caller's ACL + per-row RLS predicate before returning typed rows.
                method @ (Method::RegisterServer { .. } | Method::ListRegisteredServers { .. }) => dispatch_cluster_admin_methods_arm_4(ctx, method).await,
        other => return ControlFlow::Continue(other),
    })
}

/// RF-020 Agent Library is self-routing and tenant-bound, but it is not part
/// of the cluster-admin backend. Keep its owner opening and typed operations
/// on the authenticated request context before the M3 admin handler resolves a
/// graph backend.
async fn dispatch_cluster_admin_methods_arm_0(ctx: DispatchCtx<'_>, method: Method) -> Response {
    #[allow(unused_variables)]
    let DispatchCtx {
        state,
        req,
        verified_context,
        state_machine_authorized,
        identity_bootstrap,
    } = ctx;
    match method {
                method @ (Method::Reshard { .. }
        | Method::CatalogAssign { .. }
        | Method::CatalogReassign { .. }
        | Method::CatalogRemove { .. }
        | Method::CatalogList
        | Method::RebalancePlan { .. }
        | Method::RebalanceExecute { .. }
        // ── Online backup / restore + PITR (CONCEPT:MEDULLA-KG.sharding.reshard-on-restore) ──────────
        // Routed through the SAME admin handler: self-routing service-level DR ops that
        // reach the concrete redb backend via `as_redb`. Non-redb builds return a clean
        // "not available" error from the handler.
        | Method::Backup { .. }
        | Method::Restore { .. }
        | Method::ReleaseHold { .. }
        // MEDULLA-CONTRACT-R054: the served contract read answers through the
        // same admin seam; it needs no durable substrates.
        | Method::DescribeContract { .. }
        // MEDULLA-OBSERVE-R006.1: the runtime introspection read, same seam.
        | Method::Introspect { .. }
        // MEDULLA-OBSERVE-R010.1: the on-demand profile, same seam.
        | Method::Profile { .. }) => {
            dispatch_boxed(
                async {
    let req_id = req.id;
    let req_agent_id = req.agent_id.clone();
    {
            #[cfg(feature = "jobs")]
            let passed_schedules = match &method {
                Method::ReleaseHold { .. } => {
                    match medulla_handler_jobs::jobs::passed_schedules(state).await {
                        Ok(passed) => passed,
                        Err(error) => return Response::err(req_id, error),
                    }
                }
                _ => Default::default(),
            };
            #[cfg(not(feature = "jobs"))]
            let passed_schedules = Default::default();
            match medulla_handler_admin::admin::try_handle(
                state,
                req_id,
                req_agent_id.as_deref(),
                verified_context.attempt_nonce(),
                passed_schedules,
                method,
            )
            .await
            {
                Ok(resp) => resp,
                // Unreachable: every variant matched above is an admin method.
                Err(_) => Response::err(req_id, "admin dispatch routing error"),
            }
        }
}
            )
            .await
        }
        _ => Response::err(req.id, "router dispatch helper routing mismatch"),
    }
}

async fn dispatch_cluster_admin_methods_arm_1(ctx: DispatchCtx<'_>, method: Method) -> Response {
    #[allow(unused_variables)]
    let DispatchCtx {
        state,
        req,
        verified_context,
        state_machine_authorized,
        identity_bootstrap,
    } = ctx;
    match method {
        method @ (Method::PlacementRoute { .. } | Method::PlacementAdmin { .. }) => {
            dispatch_boxed(async {
                let req_id = req.id;
                {
                    match medulla_handler_graph::placement::try_handle(state, req_id, method).await
                    {
                        Ok(resp) => resp,
                        // Unreachable: every variant matched above is a placement method.
                        Err(_) => Response::err(req_id, "placement dispatch routing error"),
                    }
                }
            })
            .await
        }
        _ => Response::err(req.id, "router dispatch helper routing mismatch"),
    }
}

async fn dispatch_cluster_admin_methods_arm_2(ctx: DispatchCtx<'_>, method: Method) -> Response {
    #[allow(unused_variables)]
    let DispatchCtx {
        state,
        req,
        verified_context,
        state_machine_authorized,
        identity_bootstrap,
    } = ctx;
    match method {
        method @ (Method::RaftAddLearner { .. } | Method::RaftChangeMembership { .. }) => {
            dispatch_boxed(async {
                let req_id = req.id;
                {
                    match medulla_handler_admin_content::raft_admin::try_handle(
                        state, req_id, method,
                    )
                    .await
                    {
                        Ok(resp) => resp,
                        // Unreachable: both variants matched above are raft-admin methods.
                        Err(_) => Response::err(req_id, "raft-admin dispatch routing error"),
                    }
                }
            })
            .await
        }
        _ => Response::err(req.id, "router dispatch helper routing mismatch"),
    }
}

async fn dispatch_cluster_admin_methods_arm_3(ctx: DispatchCtx<'_>, method: Method) -> Response {
    #[allow(unused_variables)]
    let DispatchCtx {
        state,
        req,
        verified_context,
        state_machine_authorized,
        identity_bootstrap,
    } = ctx;
    match method {
        method @ Method::ClusterMembers => {
            dispatch_boxed(async {
                let req_id = req.id;
                {
                    match medulla_handler_graph::topology::try_handle(
                        state,
                        req_id,
                        method,
                        verified_context,
                    )
                    .await
                    {
                        Ok(resp) => resp,
                        // Unreachable: the matched variant is the topology method.
                        Err(_) => Response::err(req_id, "cluster topology dispatch routing error"),
                    }
                }
            })
            .await
        }
        _ => Response::err(req.id, "router dispatch helper routing mismatch"),
    }
}

async fn dispatch_cluster_admin_methods_arm_4(ctx: DispatchCtx<'_>, method: Method) -> Response {
    #[allow(unused_variables)]
    let DispatchCtx {
        state,
        req,
        verified_context,
        state_machine_authorized,
        identity_bootstrap,
    } = ctx;
    match method {
        Method::RegisterServer {
            name,
            url,
            resources_json,
            ttl_secs,
            transport,
            desired,
        } => {
            dispatch_boxed(async {
                let req_agent_id = req.agent_id.clone();
                let registration = ServerRegistration {
                    name,
                    url,
                    resources_json,
                    ttl_secs,
                    transport,
                    desired,
                };
                handle_register_server(
                    state,
                    req.id,
                    req_agent_id.as_deref(),
                    verified_context,
                    registration,
                )
                .await
            })
            .await
        }
        Method::ListRegisteredServers { request } => {
            dispatch_boxed(async {
                handle_list_registered_servers(state, req.id, verified_context, request).await
            })
            .await
        }
        _ => Response::err(req.id, "router dispatch helper routing mismatch"),
    }
}
/// The op families whose writes self-translate into graph primitives, each
/// its own arm so neither adds a branch to another dispatcher:
///
/// * the fleet catalog (EH-345) -- the server registry's discovery and override
///   records and the projection joining them with connector-pack components;
///   fleet-wide, always `__commons__`, never request-graph scoped;
/// * policy evolution (EH-346/EH-347) -- immutable capability, capture,
///   model-policy version, training-run and evaluation records in the REQUEST
///   graph, beside the trajectories they describe.
pub async fn dispatch_graph_translated_op_families(
    ctx: DispatchCtx<'_>,
    method: Method,
) -> ControlFlow<Response, Method> {
    let DispatchCtx {
        state,
        req,
        verified_context,
        ..
    } = ctx;
    let caller = req.agent_id.as_deref();
    let response = match method {
        Method::FleetCatalog { op } => {
            dispatch_boxed(handle_fleet_catalog(
                state,
                req.id,
                caller,
                verified_context,
                *op,
            ))
            .await
        }
        Method::PolicyEvolution { op } => {
            let target = PolicyEvolutionTarget {
                req_id: req.id,
                graph: &req.graph,
                caller,
            };
            dispatch_boxed(handle_policy_evolution(
                state,
                target,
                verified_context,
                *op,
            ))
            .await
        }
        other => return ControlFlow::Continue(other),
    };
    ControlFlow::Break(response)
}

pub async fn dispatch_agent_library_methods(
    ctx: DispatchCtx<'_>,
    method: Method,
) -> ControlFlow<Response, Method> {
    let DispatchCtx {
        state,
        req,
        verified_context,
        ..
    } = ctx;
    ControlFlow::Break(match method {
        Method::AgentLibrary { op } => {
            #[cfg(feature = "redb")]
            {
                // Placed on the heap like `dispatch_boxed`, which only takes a `Response` future:
                // this one answers the outcome that also names the published entry.
                let outcome = Box::pin(async {
                    medulla_handler_admin_content::admin::handle_agent_library(
                        state,
                        req.id,
                        verified_context,
                        op,
                    )
                    .await
                })
                .await;
                // MEDULLA-TYPED-PACKS-R108.3: a published entry is cataloged by the one emitter.
                #[cfg(feature = "rdf")]
                if let (Some(entry), None) = (&outcome.published, outcome.response.refusal_text()) {
                    let emitted = super::catalog_emit::commit_asset(
                        state,
                        req,
                        verified_context,
                        &req.graph,
                        medulla_catalog::emit::AssetRecord::AgentVersion(entry),
                    )
                    .await;
                    return ControlFlow::Break(super::catalog_emit::after_emit(
                        outcome.response,
                        req.id,
                        emitted,
                    ));
                }
                outcome.response
            }
            #[cfg(not(feature = "redb"))]
            {
                let _ = (state, verified_context, op);
                Response::err(
                    req.id,
                    "Agent Library is not available in this build (requires the `redb` feature)",
                )
            }
        }
        Method::AgentGraph { op } => {
            #[cfg(feature = "redb")]
            {
                dispatch_boxed(async {
                    medulla_handler_admin_content::admin::handle_agent_graph(
                        state,
                        req.id,
                        verified_context,
                        op,
                    )
                    .await
                })
                .await
            }
            #[cfg(not(feature = "redb"))]
            {
                let _ = (state, verified_context, op);
                Response::err(
                    req.id,
                    "Agent graphs are not available in this build (requires the `redb` feature)",
                )
            }
        }
        Method::AgentComponent { op } => {
            #[cfg(feature = "redb")]
            {
                dispatch_boxed(async {
                    medulla_handler_admin_content::admin::handle_agent_component(
                        state,
                        req.id,
                        verified_context,
                        op,
                    )
                    .await
                })
                .await
            }
            #[cfg(not(feature = "redb"))]
            {
                let _ = (state, verified_context, op);
                Response::err(
                    req.id,
                    "Agent components are not available in this build (requires `redb`)",
                )
            }
        }
        // MEDULLA-MEDIA-VOCAB-R001.102.2: one bookmark search over the `bookmark` semantic index.
        Method::BookmarkSemanticSearch { request } => {
            #[cfg(all(feature = "ann-redb", feature = "query"))]
            {
                dispatch_boxed(super::bookmark::handle_bookmark_search(
                    state,
                    &req.graph,
                    req.id,
                    verified_context,
                    *request,
                ))
                .await
            }
            #[cfg(not(all(feature = "ann-redb", feature = "query")))]
            {
                let _ = (state, verified_context, request);
                Response::err(
                    req.id,
                    "Bookmark search is not available in this build (requires `ann-redb` and `query`)",
                )
            }
        }
        // MEDULLA-MEDIA-VOCAB-R001.103, R001.104: a read of stored records.
        Method::CodeExplanationRead { request } => {
            dispatch_boxed(super::record_reads::handle_code_explanation_read(
                state,
                &req.graph,
                req.id,
                verified_context,
                *request,
            ))
            .await
        }
        // MEDULLA-MEDIA-VOCAB-R001.103, R001.104: a read of stored records.
        Method::CodeExplanationNotes { request } => {
            dispatch_boxed(super::record_reads::handle_code_explanation_notes(
                state,
                &req.graph,
                req.id,
                verified_context,
                *request,
            ))
            .await
        }
        // MEDULLA-MEDIA-VOCAB-R001.103, R001.104: a read of stored records.
        Method::DesignSkillSequenceRead { request } => {
            dispatch_boxed(super::record_reads::handle_design_skill_sequence_read(
                state,
                &req.graph,
                req.id,
                verified_context,
                *request,
            ))
            .await
        }
        // MEDULLA-MEDIA-VOCAB-R001.103, R001.104: a read of stored records.
        Method::DesignArtifactRead { request } => {
            dispatch_boxed(super::record_reads::handle_design_artifact_read(
                state,
                &req.graph,
                req.id,
                verified_context,
                *request,
            ))
            .await
        }
        Method::SemanticIndex { op } => {
            #[cfg(all(feature = "ann-redb", feature = "query"))]
            {
                let state_embedder = state.read().await.text_embedder_override.clone();
                dispatch_boxed(async {
                    medulla_handler_retrieve::semantic_index::handle_semantic_index(
                        state,
                        req.id,
                        verified_context,
                        &super::graph_source::RouterGraphSource {
                            state,
                            verified: verified_context,
                        },
                        &|| {
                            medulla_server_ops::api::query_txn::query_support::state_text_encoder_identity(
                                state_embedder.as_ref(),
                            )
                                .and_then(|identity| {
                                    medulla_server_ops::api::query_txn::query_support::pin_embedding_space(
                                        &identity,
                                    )
                                    .ok()
                                })
                        },
                        op,
                    )
                    .await
                })
                .await
            }
            #[cfg(not(all(feature = "ann-redb", feature = "query")))]
            {
                let _ = (state, verified_context, op);
                Response::err(
                    req.id,
                    "The semantic index is not available in this build (requires `ann-redb` and `query`)",
                )
            }
        }
        Method::ConceptLineage { op } => {
            #[cfg(feature = "redb")]
            {
                dispatch_boxed(async {
                    medulla_handler_admin_content::admin::concept_lineage::handle(
                        state,
                        req.id,
                        verified_context,
                        *op,
                    )
                    .await
                })
                .await
            }
            #[cfg(not(feature = "redb"))]
            {
                let _ = (state, verified_context, op);
                Response::err(
                    req.id,
                    "Concept lineage is not available in this build (requires `redb`)",
                )
            }
        }
        Method::AgentTemplate { op } => {
            #[cfg(feature = "redb")]
            {
                dispatch_boxed(async {
                    medulla_handler_admin_content::admin::handle_agent_template(
                        state,
                        req.id,
                        verified_context,
                        op,
                    )
                    .await
                })
                .await
            }
            #[cfg(not(feature = "redb"))]
            {
                let _ = (state, verified_context, op);
                Response::err(
                    req.id,
                    "Agent templates are not available in this build (requires `redb`)",
                )
            }
        }
        other => return ControlFlow::Continue(other),
    })
}

/// Self-routing compute and media surfaces: the durable analytics-job plane,
/// statechart programs, quantum programs, speech recognition and static
/// visualization export. Each runs a program or a model rather than touching
/// the graph directly, so none of them is identity or admin — the pre-domain
/// cut had all five in `dispatch_identity_and_admin_methods`.
///
/// Hands a method it does not own back as `ControlFlow::Continue`.
pub async fn dispatch_compute_and_media_methods(
    ctx: DispatchCtx<'_>,
    method: Method,
) -> ControlFlow<Response, Method> {
    // Every arm of this domain is feature-gated: with none of them compiled
    // in the group owns no method and passes everything through.
    #[cfg(not(any(
        feature = "jobs",
        feature = "statechart",
        feature = "quantum-agent-api",
        feature = "asr-whisper",
        feature = "viz-static-export"
    )))]
    {
        let _ = ctx;
        ControlFlow::Continue(method)
    }
    #[cfg(any(
        feature = "jobs",
        feature = "statechart",
        feature = "quantum-agent-api",
        feature = "asr-whisper",
        feature = "viz-static-export"
    ))]
    {
        #[allow(unused_variables)]
        let DispatchCtx {
            state,
            req,
            verified_context,
            ..
        } = ctx;
        ControlFlow::Break(match method {
            // ── Durable analytics-job plane (CONCEPT:INT-P2-1, feature `jobs`) ──────────
            // NOT graph-scoped (own `jobs.redb`, keyed by `job_id`) — self-routes here,
            // BEFORE the per-graph `dispatch_graph_op` chain, exactly like `TsAppend`/
            // `Kv*`/`CreateChannel` above. See `handlers/jobs.rs` module docs.
            #[cfg(feature = "jobs")]
            method @ Method::AnalyticsJob { .. } => {
                dispatch_compute_and_media_methods_arm_0(ctx, method).await
            }
            // MEDULLA-DURABLE-KERNEL-R072: the served task queue is a typed facade over
            // the same `jobs.redb` store, so it self-routes beside `AnalyticsJob`.
            #[cfg(feature = "jobs")]
            method @ (Method::TaskQueueEnqueue { .. }
            | Method::TaskQueueClaim { .. }
            | Method::TaskQueueRenew { .. }
            | Method::TaskQueueAck { .. }
            | Method::DeadLetterList { .. }
            | Method::DeadLetterRedrive { .. }) => dispatch_task_queue_arm(ctx, method).await,
            // MEDULLA-DURABLE-KERNEL-R076.2: scheduler settings live in the same store.
            #[cfg(feature = "jobs")]
            method @ (Method::GetSchedulerConfig
            | Method::SetSchedulerConfig { .. }
            | Method::DowntimeSelections { .. }) => {
                dispatch_scheduler_config_arm(ctx, method).await
            }
            // MEDULLA-DURABLE-KERNEL-R074.2: the served worker registry.
            #[cfg(feature = "jobs")]
            method @ (Method::WorkerRegister { .. }
            | Method::WorkerHeartbeat { .. }
            | Method::AdmitWorkerTask { .. }) => dispatch_worker_registry_arm(ctx, method).await,

            // ── Native statechart engine (CONCEPT:INT-P2-2, feature `statechart`) ───────
            // NOT graph-scoped (own `statecharts.redb`, keyed by def_id/instance_id) —
            // self-routes here, BEFORE the per-graph `dispatch_graph_op` chain, exactly
            // like `AnalyticsJob` above. See `handlers/statechart.rs` module docs.
            #[cfg(feature = "statechart")]
            method @ Method::Statechart { .. } => {
                dispatch_compute_and_media_methods_arm_1(ctx, method).await
            }

            // ── Agent-facing quantum control plane (Q8, CONCEPT:MEDULLA-KG.compute.quantum-agent-api,
            // feature `quantum-agent-api`) ──────────────────────────────────────────
            // NOT graph-scoped (pure compute -- reads no persisted graph state, writes
            // nothing durable) — self-routes here, BEFORE the per-graph `dispatch_graph_op`
            // chain, exactly like `AnalyticsJob`/`Statechart` above. See
            // `handlers::quantum`'s module docs for the full reachability/exactness/audit
            // contract this closes (program doc: "no job-plane, no wire protocol Method,
            // and no KG concept mapping" — the wire protocol Method half ends here).
            #[cfg(feature = "quantum-agent-api")]
            method @ Method::Quantum { .. } => {
                dispatch_compute_and_media_methods_arm_2(ctx, method).await
            }
            // ── Native ASR provider surface (GOC-33, `OWNER-VOICE-ASR`, feature
            // `asr-whisper`) ─────────────────────────────────────────────────
            // NOT graph-scoped (a transcription reads no persisted graph state and
            // commits no durable asr.result.v1 here) — self-routes here, BEFORE the
            // per-graph `dispatch_graph_op` chain, exactly like `Quantum`/`Viz` above.
            // See `handlers::asr`'s module doc for the authority boundary.
            #[cfg(feature = "asr-whisper")]
            method @ Method::Asr { .. } => {
                dispatch_compute_and_media_methods_arm_3(ctx, method).await
            }
            // ── Native visualization render surface (D-VZ-1 lanes V4/V6, feature
            // `viz-static-export`) ──────────────────────────────────────────────
            // NOT graph-scoped (a render builds a FRESH ephemeral per-request
            // ColumnStore, never reads a live GraphCore) — self-routes here, BEFORE
            // the per-graph `dispatch_graph_op` chain, exactly like
            // `AnalyticsJob`/`Statechart` above. See `handlers/viz.rs` module docs.
            // Gated on `viz-static-export` (not bare `viz`, which `medulla-types` alone
            // already gates the wire `Method::Viz` variant on) — a deliberate,
            // documented deviation: the handler needs a real ColumnStore + export
            // backend to do anything, which only exist at that tier.
            #[cfg(feature = "viz-static-export")]
            method @ Method::Viz { .. } => {
                dispatch_compute_and_media_methods_arm_4(ctx, method).await
            }
            other => return ControlFlow::Continue(other),
        })
    }
}

#[cfg(feature = "jobs")]
async fn dispatch_compute_and_media_methods_arm_0(
    ctx: DispatchCtx<'_>,
    method: Method,
) -> Response {
    #[allow(unused_variables)]
    let DispatchCtx {
        state,
        req,
        verified_context,
        state_machine_authorized,
        identity_bootstrap,
    } = ctx;
    match method {
        Method::AnalyticsJob { op } => {
            dispatch_boxed(async {
                let req_id = req.id;
                {
                    // Worker fencing identity and durable actor attribution come from the
                    // authenticated context, never from the unsigned request envelope's
                    // display/agent field.
                    let carrier = match CarrierAuthority::from_verified(verified_context) {
                        Ok(authority) => authority,
                        Err(denied) => return Response::err(req_id, denied),
                    };
                    let response = medulla_handler_jobs::jobs::handle(
                        state,
                        req_id,
                        &carrier,
                        verified_context.attempt_nonce(),
                        verified_context.allows_analytics_worker(),
                        verified_context,
                        op,
                    )
                    .await;
                    let restored = state.read().await.hold.was_restored();
                    medulla_handler_jobs::jobs::name_lost_job(response, restored)
                }
            })
            .await
        }
        _ => Response::err(req.id, "router dispatch helper routing mismatch"),
    }
}

#[cfg(feature = "jobs")]
async fn dispatch_task_queue_arm(ctx: DispatchCtx<'_>, method: Method) -> Response {
    // MEDULLA-INGEST-WORKER-R605.2: a page ack that carries a drain report.
    if matches!(&method, Method::TaskQueueAck { drain: Some(_), .. }) {
        return dispatch_boxed(
            medulla_server_router_boundary::dispatch::router::source_ingest::ack_drain_page(
                ctx, method,
            ),
        )
        .await;
    }
    let DispatchCtx {
        state,
        req,
        verified_context,
        ..
    } = ctx;
    dispatch_boxed(async {
        match medulla_handler_jobs_workers::task_queue::try_handle(
            state,
            req.id,
            verified_context,
            method,
        )
        .await
        {
            Ok(response) => response,
            Err(_) => Response::err(req.id, "router dispatch helper routing mismatch"),
        }
    })
    .await
}

#[cfg(feature = "jobs")]
async fn dispatch_worker_registry_arm(ctx: DispatchCtx<'_>, method: Method) -> Response {
    let DispatchCtx {
        state,
        req,
        verified_context,
        ..
    } = ctx;
    dispatch_boxed(async {
        match medulla_handler_jobs_workers::worker_registry::try_handle(
            state,
            req.id,
            verified_context,
            method,
        )
        .await
        {
            Ok(response) => response,
            Err(_) => Response::err(req.id, "router dispatch helper routing mismatch"),
        }
    })
    .await
}

#[cfg(feature = "jobs")]
async fn dispatch_scheduler_config_arm(ctx: DispatchCtx<'_>, method: Method) -> Response {
    let DispatchCtx { state, req, .. } = ctx;
    dispatch_boxed(async {
        match medulla_handler_jobs_workers::scheduler_config::try_handle(state, req.id, method)
            .await
        {
            Ok(response) => response,
            Err(_) => Response::err(req.id, "router dispatch helper routing mismatch"),
        }
    })
    .await
}

#[cfg(feature = "statechart")]
async fn dispatch_compute_and_media_methods_arm_1(
    ctx: DispatchCtx<'_>,
    method: Method,
) -> Response {
    #[allow(unused_variables)]
    let DispatchCtx {
        state,
        req,
        verified_context,
        state_machine_authorized,
        identity_bootstrap,
    } = ctx;
    match method {
        Method::Statechart { op } => {
            dispatch_boxed(async {
                let req_id = req.id;
                {
                    // Durable owner attribution comes from the authenticated context, never
                    // from the unsigned request envelope's display/agent field.
                    let carrier = match CarrierAuthority::from_verified(verified_context) {
                        Ok(authority) => authority,
                        Err(denied) => return Response::err(req_id, denied),
                    };
                    medulla_handler_jobs::statechart::handle(state, req_id, &carrier, op).await
                }
            })
            .await
        }
        _ => Response::err(req.id, "router dispatch helper routing mismatch"),
    }
}

#[cfg(feature = "quantum-agent-api")]
async fn dispatch_compute_and_media_methods_arm_2(
    ctx: DispatchCtx<'_>,
    method: Method,
) -> Response {
    #[allow(unused_variables)]
    let DispatchCtx {
        state,
        req,
        verified_context,
        state_machine_authorized,
        identity_bootstrap,
    } = ctx;
    match method {
        Method::Quantum { op } => medulla_handler_compute::quantum::handle(req.id, op).await,
        _ => Response::err(req.id, "router dispatch helper routing mismatch"),
    }
}

#[cfg(feature = "asr-whisper")]
async fn dispatch_compute_and_media_methods_arm_3(
    ctx: DispatchCtx<'_>,
    method: Method,
) -> Response {
    #[allow(unused_variables)]
    let DispatchCtx {
        state,
        req,
        verified_context,
        state_machine_authorized,
        identity_bootstrap,
    } = ctx;
    match method {
        Method::Asr { op } => medulla_handler_ingest_repository::asr::handle(req.id, op).await,
        _ => Response::err(req.id, "router dispatch helper routing mismatch"),
    }
}

#[cfg(feature = "viz-static-export")]
async fn dispatch_compute_and_media_methods_arm_4(
    ctx: DispatchCtx<'_>,
    method: Method,
) -> Response {
    #[allow(unused_variables)]
    let DispatchCtx {
        state,
        req,
        verified_context,
        state_machine_authorized,
        identity_bootstrap,
    } = ctx;
    match method {
        Method::Viz { op } => {
            dispatch_boxed(async {
                let req_id = req.id;
                {
                    // No durable owner-scoped state to attribute a render to; the carrier
                    // is still resolved for parity with the sibling self-routed handlers
                    // (see `medulla_handler_compute::viz::handle`'s doc).
                    let carrier = match CarrierAuthority::from_verified(verified_context) {
                        Ok(authority) => authority,
                        Err(denied) => return Response::err(req_id, denied),
                    };
                    medulla_handler_compute::viz::handle(state, req_id, &carrier, op).await
                }
            })
            .await
        }
        _ => Response::err(req.id, "router dispatch helper routing mismatch"),
    }
}
