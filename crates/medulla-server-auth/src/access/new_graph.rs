//! Who may give a new graph a name that is kept (MEDULLA-IDENTITY-R765.13).

use medulla_identity_core_types::acl::RbacAction;
use medulla_protocol_types_result_contract::support_04::GraphType;
use medulla_server_api::state::ServerState;
use medulla_server_api_knob_config::authority_context::VerifiedRequestContext;
use medulla_server_api_knob_config::carrier::CarrierAuthority;

use medulla_isolation::isolation::AccessLevel;

use super::{check_graph_access, holds_right_on_all_work_items, CONTROL_GRAPH};

/// Refuse a new graph `name` of `graph_type` when the name is kept for somebody else than the
/// caller of `context`.
///
/// The control graph holds the work items of every tenant and is not there from the first start.
/// It is made only by a caller with Admin on it by its own standing, such as the System identity,
/// and only with the type that names no tenant.
pub fn admit_new_graph(
    state: &ServerState,
    context: &VerifiedRequestContext,
    name: &str,
    graph_type: GraphType,
) -> Result<(), String> {
    if name != CONTROL_GRAPH {
        return medulla_core::registry::admit_new_graph_name(name, graph_type, context.tenant());
    }
    let admin =
        || holds_right_on_all_work_items(&state.isolation, context, name, RbacAction::Admin);
    if state.registry.exists(name) || (graph_type == GraphType::Global && admin()) {
        return Ok(());
    }
    Err(format!(
        "RESERVED_GRAPH_NAME: '{name}' holds the work items of every tenant; an identity with \
         Admin on it creates it with the graph type Global"
    ))
}

/// Refuse a graph that a request makes by naming it, when the caller of `context` could not write
/// it once it is there (MEDULLA-FEDERATED-QUERY-R749.4). Every way that creates a graph for the
/// rows it is about to write asks this before it creates the first one. The answer is the one of
/// a graph that exists.
pub fn admit_graph_made_by_name(
    state: &ServerState,
    context: &VerifiedRequestContext,
    name: &str,
    graph_type: GraphType,
) -> Result<(), String> {
    let caller = context.agent_id();
    let tenant = CarrierAuthority::from_verified(context)?;
    // The owner its creation records (MEDULLA-IDENTITY-R765.1).
    let owner = match graph_type {
        GraphType::Tenant => tenant.tenant_scope(),
        _ => caller,
    };
    let write = AccessLevel::Write;
    check_graph_access(
        &state.isolation,
        Some(caller),
        name,
        graph_type,
        Some(owner),
        None,
        write,
    )
}

#[cfg(all(test, feature = "security"))]
mod tests {
    use super::*;

    fn caller(agent: &str) -> VerifiedRequestContext {
        let mut claims = VerifiedRequestContext::anonymous_local(None)
            .claims()
            .clone();
        claims.agent_id = agent.to_string();
        claims.principal = agent.to_string();
        VerifiedRequestContext::from_verified_claims_with_nonce(claims, agent.to_string(), None)
    }

    // spec: MEDULLA-IDENTITY-R765.13
    #[test]
    fn the_control_graph_is_made_by_an_identity_with_admin_on_it() {
        let mut state = ServerState::new_for_test("secret", ServerState::test_isolation("system"));
        let admit = |state: &ServerState, agent: &str, graph_type| {
            admit_new_graph(state, &caller(agent), CONTROL_GRAPH, graph_type)
        };
        admit(&state, "system", GraphType::Global).unwrap();
        for (agent, graph_type) in [
            ("system", GraphType::Agent),
            ("system", GraphType::Tenant),
            ("stranger", GraphType::Global),
        ] {
            let refused = admit(&state, agent, graph_type).unwrap_err();
            assert!(refused.starts_with("RESERVED_GRAPH_NAME"), "{refused}");
        }
        // A graph that exists answers as every graph that exists.
        let _ = state
            .registry
            .create_graph(CONTROL_GRAPH, GraphType::Global, None);
        admit(&state, "stranger", GraphType::Global).unwrap();
    }
}
