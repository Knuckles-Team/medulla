//! Service-level methods: ping, capabilities, health and shutdown. `Health` carries the readiness
//! report (MEDULLA-OBSERVE-R007.2) and answers within `observe.health_deadline_ms`
//! (MEDULLA-OBSERVE-R007.3).

use super::*;
use medulla_server_api_knob_config::carrier::CarrierAuthority;
use medulla_server_graph_request_boundary::dispatch::shared::timed_read;

/// Process-level service control: liveness, readiness, in-flight request
/// cancellation and shutdown. None of these resolves a graph.
///
/// Hands a method it does not own back as `ControlFlow::Continue`.
pub async fn dispatch_service_control_methods(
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
        // ── Service-level ────────────────────────────────────────────
        Method::Ping => Response::ok(
            req.id,
            ResultPayload::scalar::<medulla_protocol_types_result_contract::result_contract::cluster::Ping>(
                "pong".to_string(),
            ),
        ),

        // MEDULLA-ENGINE-PARITY-R020.2: the capability report of this build.
        Method::EngineCapabilities => Response::ok(
            req.id,
            ResultPayload::of::<medulla_protocol_types_result_contract::result_contract::cluster::EngineCapabilities>(
                medulla_catalog_source_types::engine_capabilities::EngineCapabilities::for_build(
                    cfg!(feature = "pgwire"),
                    cfg!(feature = "raft"),
                    Some(
                        medulla_mutation_types_harness_metrics::pg_operational_surface::PgCompatibilityMatrix::with_served_forms()
                            .digest(),
                    ),
                ),
            ),
        ),

        Method::Health => dispatch_boxed(health_response(state, verified_context, req.id)).await,

        // MEDULLA-INGEST-WORKER-R001.18: the ingest worker series, read from the metrics registry.
        Method::IngestWorkerStatus => Response::ok(
            req.id,
            ResultPayload::of::<
                medulla_protocol_types_result_contract::result_contract::cluster::IngestWorkerStatus,
            >(medulla_kernel::metrics::process().ingest_status()),
        ),

        // L36: cooperative cancellation of an in-flight request by its `req_id` (CONCEPT:MEDULLA-KG.query.streaming-spillable-collect).
        // Service-level (no graph resolution needed — the registry is keyed by req_id,
        // process-wide) so it works regardless of which graph the target request is
        // running against. `false` covers every "nothing to cancel" case uniformly
        // (already finished / never cancellable / unknown id) — never an error. A caller ends
        // requests of their own; with `service:control` those of
        // everybody in their tenant (MEDULLA-IDENTITY-R760.37).
        #[cfg(feature = "query")]
        Method::CancelRequest { target_req_id } => {
            use medulla_h_query_read_explain_handlers::request_cancel::{cancel, Caller};
            match CarrierAuthority::from_verified(verified_context) {
                Ok(caller) => Response::ok(
                    req.id,
                    ResultPayload::scalar::<
                        medulla_protocol_types_result_contract::result_contract::cluster::CancelRequest,
                    >(cancel(
                        &Caller::of_carrier(&caller),
                        verified_context.allows_method("service:control", true),
                        target_req_id,
                    )),
                ),
                Err(error) => Response::err(req.id, error),
            }
        }

        Method::Shutdown => {
            dispatch_boxed(async {
                let req_id = req.id;
                {
                    info!("Shutdown requested via protocol");
                    Response::ok(
                        req_id,
                        ResultPayload::scalar::<
                            medulla_protocol_types_result_contract::result_contract::cluster::Shutdown,
                        >("shutting_down".to_string()),
                    )
                }
            })
            .await
        }
        other => return ControlFlow::Continue(other),
    })
}

/// `Health`: liveness, graph materialization counts, and the served operation set.
pub async fn health_response(
    state: &Arc<RwLock<ServerState>>,
    verified: &VerifiedRequestContext,
    req_id: u64,
) -> Response {
    // MEDULLA-OBSERVE-R007.3: the report never waits for the state without bound. A read that
    // does not come within `observe.health_deadline_ms` answers a report whose readiness holds
    // the blocker `STATE_LOCK_BUSY` and names the holder of the lock.
    let deadline =
        std::time::Duration::from_millis(medulla_observe::settings::health_deadline_ms());
    let Ok(state) = tokio::time::timeout(deadline, timed_read(state)).await else {
        return busy_health_response(req_id);
    };
    let (
        lifecycle,
        native_resource_ops_available,
        native_capacity_ops_available,
        native_work_item_ops_available,
    ) = {
        let manifests = state.registry.materialization_manifests();
        let complete = manifests.iter().filter(|manifest| manifest.valid()).count();
        let partial = manifests
            .iter()
            .filter(|manifest| {
                manifest.phase == medulla_core::registry::MaterializationPhase::Partial
            })
            .count();
        let failed = manifests
            .iter()
            .filter(|manifest| {
                manifest.phase == medulla_core::registry::MaterializationPhase::Failed
            })
            .count();
        (
            medulla_protocol_types_result_contract::result_contract::cluster::GraphLifecycleHealth {
                catalog_graphs: state.registry.catalog_len() as u64,
                resident_graphs: state.registry.resident_len() as u64,
                complete_graphs: complete as u64,
                partial_graphs: partial as u64,
                failed_graphs: failed as u64,
                all_resident_materializations_valid: partial == 0 && failed == 0,
            },
            state
                .persistence
                .as_ref()
                .is_some_and(|backend| backend.supports_native_resource_reservations()),
            state
                .persistence
                .as_ref()
                .is_some_and(|backend| backend.supports_native_capacity_leases()),
            state
                .persistence
                .as_ref()
                .is_some_and(|backend| backend.supports_native_work_item_submission()),
        )
    };
    // MEDULLA-OBSERVE-R007.8: the caller sees the graphs it may read.
    let readiness = medulla_observe::report::readiness_report(None).shown_to(|graph| {
        medulla_server_auth::access::may_see_graph(&state, verified.agent_id(), graph)
    });
    let undeclared_vector_graphs = undeclared_vector_graphs(&state, verified);
    // The state is read; the rest of the report needs no lock.
    drop(state);
    let uptime_s = 0; // you can capture start time in ServerState
    let mem_bytes = 0;
    let mut served_ops = registry_served_ops();
    append_native_resource_ops(&mut served_ops, native_resource_ops_available);
    append_native_capacity_ops(&mut served_ops, native_capacity_ops_available);
    append_native_work_item_ops(&mut served_ops, native_work_item_ops_available);
    // ``version`` + ``ops`` let clients negotiate capabilities (e.g. only
    // use ``ParseFiles`` against an engine that advertises it) and fall
    // back gracefully against an older binary. (CONCEPT:MEDULLA-KG.query.dispatch-routing)
    Response::ok(
        req_id,
        ResultPayload::of::<medulla_protocol_types_result_contract::result_contract::cluster::Health>(
            medulla_protocol_types_result_contract::result_contract::cluster::HealthReport {
                uptime_s,
                mem_bytes,
                version: medulla_version::VERSION.to_string(),
                build_profile: build_profile().to_string(),
                graph_lifecycle: lifecycle,
                ops: served_ops.into_iter().map(str::to_string).collect(),
                readiness: Some(readiness),
                undeclared_vector_graphs,
            },
        ),
    )
}

/// The open graphs `verified` may see whose first vector made the declaration, by name. A graph
/// whose vectors are being written is passed over: the report waits for no write.
fn undeclared_vector_graphs(state: &ServerState, verified: &VerifiedRequestContext) -> Vec<String> {
    let mut found: Vec<String> = Vec::new();
    state.registry.for_each_entry(|entry| {
        let by_first_vector = entry.core.semantic_store.try_read().is_some_and(|store| {
            store.declaration().is_some_and(|declaration| {
                declaration.origin == medulla_index_types::embedding::DeclarationOrigin::FirstVector
            })
        });
        if by_first_vector
            && medulla_server_auth::access::may_see_graph(state, verified.agent_id(), &entry.name)
        {
            found.push(entry.name.clone());
        }
    });
    found.sort();
    found
}

/// The `Health` answer of a call that could not read the state within the deadline: no counts
/// of the graph lifecycle, and a readiness report with the blocker `STATE_LOCK_BUSY` that names
/// the holder of the lock (MEDULLA-OBSERVE-R007.3).
fn busy_health_response(req_id: u64) -> Response {
    let holder = medulla_observe::locks()
        .snapshot()
        .into_iter()
        .find(|site| site.name == "server_state")
        .and_then(|site| site.holder);
    // Without the state nobody can say which graphs the caller may see.
    let readiness = medulla_observe::report::readiness_report(Some(holder)).shown_to(|_| false);
    Response::ok(
        req_id,
        ResultPayload::of::<medulla_protocol_types_result_contract::result_contract::cluster::Health>(
            medulla_protocol_types_result_contract::result_contract::cluster::HealthReport {
                uptime_s: 0,
                mem_bytes: 0,
                version: medulla_version::VERSION.to_string(),
                build_profile: build_profile().to_string(),
                graph_lifecycle:
                    medulla_protocol_types_result_contract::result_contract::cluster::GraphLifecycleHealth {
                        catalog_graphs: 0,
                        resident_graphs: 0,
                        complete_graphs: 0,
                        partial_graphs: 0,
                        failed_graphs: 0,
                        all_resident_materializations_valid: false,
                    },
                ops: Vec::new(),
                readiness: Some(readiness),
                undeclared_vector_graphs: Vec::new(),
            },
        ),
    )
}

/// The cargo profile of this binary, as `Health` reports it.
const fn build_profile() -> &'static str {
    if cfg!(debug_assertions) {
        "debug"
    } else {
        "release"
    }
}

/// Registry methods whose handler needs a server feature the method registry
/// does not mirror, paired with whether this build compiled it.
const BUILD_GATED_OPS: &[(&str, bool)] = &[("ResourceStatsPage", cfg!(feature = "cost"))];

/// Methods advertised only when the persistence backend declares support; the
/// `append_native_*` helpers own both the lists and the runtime condition.
fn backend_gated_ops() -> Vec<&'static str> {
    let mut ops = Vec::new();
    append_native_resource_ops(&mut ops, true);
    append_native_capacity_ops(&mut ops, true);
    append_native_work_item_ops(&mut ops, true);
    ops
}

/// Every method this build's registry (`medulla_capabilities::method_descriptors`,
/// the one the dispatcher is policy-checked against) serves unconditionally:
/// the registry minus backend-gated methods (appended by their own condition),
/// and methods whose server feature is absent. Never a hand list, so a served method cannot be
/// missing from `client.supports(..)`.
fn registry_served_ops() -> Vec<&'static str> {
    let backend_gated = backend_gated_ops();
    medulla_capabilities::method_descriptors()
        .map(|descriptor| descriptor.id.as_str())
        .filter(|id| !backend_gated.contains(id) && !build_absent(id))
        .collect()
}

fn build_absent(id: &str) -> bool {
    BUILD_GATED_OPS
        .iter()
        .any(|(gated, compiled)| *gated == id && !compiled)
}

#[cfg(test)]
mod health_ops_tests {
    use super::*;

    /// R5 (au-core): `AgentComponent` was served but absent from the old hand
    /// list, so `client.supports("AgentComponent")` answered false.
    #[test]
    fn served_registry_methods_are_advertised() {
        let served = registry_served_ops();
        for id in [
            "AgentComponent",
            "ConnectorPack",
            "CommitWorkItemResult",
            "Health",
        ] {
            assert!(served.contains(&id), "{id} is served but not advertised");
        }
    }

    /// Every withholding list names real registry methods (a stale or
    /// misspelt entry would silently advertise nothing and withhold nothing),
    /// and nothing withheld is advertised.
    #[test]
    fn withheld_methods_are_registry_methods_and_never_advertised() {
        let registry: Vec<&str> = medulla_capabilities::method_descriptors()
            .map(|descriptor| descriptor.id.as_str())
            .collect();
        let served = registry_served_ops();
        let build_gated = BUILD_GATED_OPS.iter().map(|(id, _)| *id);
        for id in backend_gated_ops() {
            // `Method.field` withholds one field of a served method.
            let (method, field) = id.split_once('.').map_or((id, None), |(m, f)| (m, Some(f)));
            assert!(registry.contains(&method), "{id} is not a registry method");
            assert!(field.is_none() || served.contains(&method), "{id}");
            assert!(!served.contains(&id), "{id} is withheld but advertised");
        }
        for id in build_gated {
            assert!(registry.contains(&id), "{id} is not a registry method");
            assert_eq!(served.contains(&id), !build_absent(id), "{id}");
        }
    }
}
