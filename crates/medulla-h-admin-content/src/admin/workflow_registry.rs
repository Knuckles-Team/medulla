//! Workflow registry reads (MEDULLA-DECISION-ENGINE-R166.3, R166.4).
//!
//! `WorkflowRegistry::Read` is a graph read: this catalog admin route carries
//! reads only and holds no write. The registration is looked up on the caller's
//! row-level-security projection of the request graph, so a node the caller
//! cannot see is an unknown identity, then answered through
//! `WorkflowRegistry::read` by [`read_registration`].

use std::sync::Arc;

use medulla_graph_core::graph::GraphCore;
use medulla_isolation::isolation::AccessLevel;
use medulla_protocol_types_result_contract::result_contract::coordination::{
    WorkflowRegistryRead, WorkflowRegistryTimetable,
};
use medulla_protocol_types_result_contract::support_04::{Response, ResultPayload};
use medulla_server_api::state::ServerState;
use medulla_server_api_knob_config::authority_context::VerifiedRequestContext;
use medulla_server_api_knob_config::carrier::GraphReadAuthority;
use medulla_work_types_orchestration::orchestration::workflows::{
    read_registration, steps_timetable, TimetableSource, WorkflowIdentity,
    WorkflowRegistrationEntry, WorkflowRegistryError, WorkflowRegistryOp, WorkflowTimetable,
};
use tokio::sync::RwLock;

/// Read `identity` from the nodes of `core` the caller `caller_scope` can see.
pub fn read_from_core(
    core: &GraphCore,
    caller_scope: &str,
    identity: &WorkflowIdentity,
) -> Result<WorkflowRegistrationEntry, WorkflowRegistryError> {
    let node_id = WorkflowRegistrationEntry::node_id(identity);
    let stored = core
        .get_node_properties(&node_id)
        .and_then(|blob| medulla_types::msgpack::decode_property_object(&blob).ok());
    read_registration(stored.as_ref(), caller_scope, identity)
}

/// The catalog admin route of the reads of `Method::WorkflowRegistry`.
pub async fn handle_workflow_registry_query(
    state: &Arc<RwLock<ServerState>>,
    req_id: u64,
    graph: &str,
    verified: &VerifiedRequestContext,
    op: WorkflowRegistryOp,
) -> Response {
    match op {
        WorkflowRegistryOp::Register { .. } => Response::err(
            req_id,
            "INVALID_ARGUMENT: a WorkflowRegistry register is served by the mutation gateway",
        ),
        WorkflowRegistryOp::Read { identity } => {
            handle_workflow_registry_read(state, req_id, graph, verified, identity).await
        }
        WorkflowRegistryOp::Timetable { of, places } => {
            let answer = match of {
                TimetableSource::Steps { steps } => {
                    steps_timetable(&steps, places).map(|timetable| WorkflowTimetable {
                        steps_digest: None,
                        timetable,
                    })
                }
                TimetableSource::Workflow { identity } => {
                    match read_visible(state, graph, verified, &identity).await {
                        Ok(entry) => entry.timetable(places).map(|timetable| WorkflowTimetable {
                            steps_digest: entry.steps_digest,
                            timetable,
                        }),
                        Err(refusal) => Err(refusal),
                    }
                }
            };
            match answer {
                Ok(answer) => Response::ok(
                    req_id,
                    ResultPayload::of::<WorkflowRegistryTimetable>(answer),
                ),
                Err(refusal) => Response::err(req_id, refusal),
            }
        }
    }
}

/// `Read`: the registration the caller can see.
pub async fn handle_workflow_registry_read(
    state: &Arc<RwLock<ServerState>>,
    req_id: u64,
    graph: &str,
    verified: &VerifiedRequestContext,
    identity: WorkflowIdentity,
) -> Response {
    match read_visible(state, graph, verified, &identity).await {
        Ok(entry) => Response::ok(req_id, ResultPayload::of::<WorkflowRegistryRead>(entry)),
        Err(refusal) => Response::err(req_id, refusal),
    }
}

/// The registration `identity` of `graph` as the caller sees it.
async fn read_visible(
    state: &Arc<RwLock<ServerState>>,
    graph: &str,
    verified: &VerifiedRequestContext,
    identity: &WorkflowIdentity,
) -> Result<WorkflowRegistrationEntry, String> {
    let _open =
        medulla_server_api::api::reentry::open_graphs(state, vec![graph.to_string()]).await?;
    let (core, authority) = {
        let guard = state.read().await;
        let Some(entry) = guard.registry.get(graph) else {
            return Err(format!("INVALID_ARGUMENT: unknown graph {graph}"));
        };
        medulla_server_auth::access::check_graph_access(
            &guard.isolation,
            Some(verified.agent_id()),
            graph,
            entry.graph_type,
            entry.owner.as_deref(),
            entry.importing.as_deref(),
            AccessLevel::Read,
        )?;
        let authority = GraphReadAuthority::from_verified(verified, &guard.isolation)?;
        (Arc::clone(&entry.core), authority)
    };
    let caller_scope = authority
        .carrier()
        .map(|carrier| carrier.tenant_scope())
        .unwrap_or_default();
    let projected = authority.project_core(&core);
    read_from_core(&projected, caller_scope, identity)
        .map_err(|error| format!("{}: {identity:?}", error.code()))
}
