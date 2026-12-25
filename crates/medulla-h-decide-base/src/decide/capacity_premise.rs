//! Stage 1b capacity premise for swarm topology (SWARM-TOPOLOGY-DECIDE-DESIGN
//! §5, ST-8).
//!
//! Each requested cell's headroom is read ONCE per decision, at the request's
//! `LeasePriority`, through the capacity ledger's own pricing rule
//! (`CapacityCell::available_for` over the durable usage row) -- so a
//! `BackgroundIngestion` plan never counts the reserved floor. The numbers
//! become OBSERVATION premises in the record's inputs; the plan they bound
//! still grants nothing (invariant T1): only `AcquireCapacity` does.
//!
//! A headroom the plan exceeds is named `lease:<cell>:<class>` by the model.

use medulla_agent_graph_types::agent_topology::CapacityHeadroom;
use medulla_agent_graph_types::agent_topology::CapacityScope;

use super::SharedState;
use medulla_server_api_knob_config::authority_context::VerifiedRequestContext;

/// The headroom of every cell `scope` names, in request order, for a caller that may read
/// `graph`: a capacity cell is a resource of its graph.
pub async fn headroom(
    state: &SharedState,
    verified: &VerifiedRequestContext,
    graph: &str,
    scope: &CapacityScope,
) -> Result<Vec<CapacityHeadroom>, String> {
    let read = medulla_isolation::isolation::AccessLevel::Read;
    super::stat_support::refuse_without_right(state, verified.agent_id(), graph, read).await?;
    let persistence = state.read().await.persistence.clone().ok_or_else(|| {
        "CAPACITY_UNAVAILABLE: a topology decision needs the durable capacity ledger".to_string()
    })?;
    let cells: Vec<String> = scope.cells.iter().cloned().collect();
    persistence
        .read_capacity_headroom(
            &medulla_kernel::persist::sanitize(graph),
            &cells,
            scope.priority,
        )
        .await
        .map_err(|error| format!("CAPACITY_UNAVAILABLE: {error}"))
}
