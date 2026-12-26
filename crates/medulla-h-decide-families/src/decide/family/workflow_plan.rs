//! The registration a `task_plan` question starts by its identity
//! (MEDULLA-DECISION-ENGINE-R134.111.29).
//!
//! It is read with the sight of the caller: a registration the caller cannot see is an unknown
//! identity. The record keeps what was read, so the same question is answered from it again.

use medulla_decision_program_types::decision::task_plan::workflow::{
    WorkflowStart, WORKFLOW_PARAM,
};
use medulla_decision_statistical_types::decision::statistical::errors::StatisticalErrorCode;
use medulla_decision_types::decision::statistical::{DecideRequest, TypedValue};
use medulla_h_decide_base::decide::family::support::text_param;
use medulla_h_decide_base::decide::stat_support::{
    decision_authority, invalid_parameter, readable_graph,
};
use medulla_h_decide_base::decide::SharedState;
use medulla_server_api_knob_config::authority_context::VerifiedRequestContext;
use medulla_types_contract::contract::BoundedVec;
use medulla_work_types_orchestration::orchestration::workflows::{
    read_registration, WorkflowRegistrationEntry,
};

use super::task_context::GRAPH_PARAM;

async fn registration(
    state: &SharedState,
    verified: &VerifiedRequestContext,
    graph: &str,
    start: &WorkflowStart,
) -> Result<WorkflowRegistrationEntry, String> {
    let (core, _) = readable_graph(
        state,
        verified.agent_id(),
        graph,
        StatisticalErrorCode::CandidatePlanRefused,
    )
    .await?;
    let authority = decision_authority(state, verified, &core).await?;
    let identity = start.identity();
    let node_id = WorkflowRegistrationEntry::node_id(&identity);
    let stored = core
        .get_node_properties(&node_id)
        .filter(|blob| authority.can_see_node(blob, core.is_schema_node(&node_id)))
        .and_then(|blob| medulla_types::msgpack::decode_property_object(&blob).ok());
    let scope = authority
        .carrier()
        .map(|carrier| carrier.tenant_scope())
        .unwrap_or_default();
    read_registration(stored.as_ref(), scope, &identity)
        .map_err(|refused| invalid_parameter(format!("{}: {node_id}", refused.code())))
}

/// Read the registration a question names and record it in the question's own parameter.
pub async fn with_workflow(
    state: &SharedState,
    verified: &VerifiedRequestContext,
    mut request: DecideRequest,
) -> Result<DecideRequest, String> {
    let mut params = request.params.as_slice().to_vec();
    let Some(start) = params.iter_mut().find_map(|param| match &mut param.value {
        TypedValue::Workflow(start) if param.name == WORKFLOW_PARAM => Some(start),
        _ => None,
    }) else {
        return Ok(request);
    };
    if start.registration.is_some() {
        return Err(invalid_parameter(
            "the registration is read by the engine and cannot be supplied",
        ));
    }
    let graph = text_param(&request, GRAPH_PARAM)?.ok_or_else(|| {
        invalid_parameter(format!(
            "{WORKFLOW_PARAM} needs the text param {GRAPH_PARAM}"
        ))
    })?;
    start.registration = Some(registration(state, verified, graph, start).await?);
    request.params = BoundedVec::new(params).map_err(invalid_parameter)?;
    Ok(request)
}
