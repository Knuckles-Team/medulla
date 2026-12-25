//! What a swarm-topology question reads beside the agent library: the request
//! graph's schema entailments (ST-5) and its capacity headroom (ST-8), both
//! recorded in the decision inputs so the pure decision function -- and every
//! replay of the record -- reads the same facts.

use std::sync::Arc;

use medulla_agent_graph_types::agent_topology::TopologyInputs;
use medulla_agent_graph_types::agent_topology::TopologyRequirements;
use medulla_decision_types::decision::record::TemplateFacts;
use medulla_types_contract::contract::BoundedVec;

use super::{capacity_premise, topology_schema, SharedState};
use medulla_server_api_knob_config::authority_context::VerifiedRequestContext;

/// The rows of the request graph a decision may read for its caller, behind the ordinary read
/// ACL: a copy without the rows the caller does not see and without marked ones
/// ([`super::stat_support::decision_authority`]). Every read of rows somebody else may have
/// written goes through here.
pub async fn rows_core(
    state: &SharedState,
    graph: &str,
    verified: &VerifiedRequestContext,
) -> Result<Arc<medulla_graph_core::graph::GraphCore>, String> {
    let core = graph_core(state, graph, verified).await?;
    let authority = super::stat_support::decision_authority(state, verified, &core).await?;
    medulla_kernel::kernel::dispatch_support::spawn_blocking(move || authority.project_core(&core))
        .await
        .map_err(|error| format!("graph row read task failed: {error}"))
}

/// The request graph's core, behind the ordinary read ACL, with every row in it. For what the
/// engine itself needs to decide and tells no row of: the schema, the version, a stored policy,
/// a pointer of the tenant and the head revision of a memory record. Rows are read through
/// [`rows_core`].
pub async fn graph_core(
    state: &SharedState,
    graph: &str,
    verified: &VerifiedRequestContext,
) -> Result<Arc<medulla_graph_core::graph::GraphCore>, String> {
    let read = medulla_isolation::isolation::AccessLevel::Read;
    super::stat_support::refuse_without_right(state, verified.agent_id(), graph, read).await?;
    // After a restart no graph is resident until a read asks for it; open a
    // cold one before the registry lookup.
    medulla_server_api::api::reentry::ensure_graph_resident(state, graph).await;
    let s = state.read().await;
    let entry = s
        .registry
        .loaded(graph)?
        .ok_or_else(|| format!("Graph '{graph}' not found"))?;
    medulla_server_auth::access::check_graph_access(
        &s.isolation,
        Some(verified.agent_id()),
        graph,
        entry.graph_type,
        entry.owner.as_deref(),
        entry.importing.as_deref(),
        read,
    )?;
    Ok(entry.core.clone())
}

fn bounded<T, const N: usize>(values: Vec<T>, what: &str) -> Result<BoundedVec<T, N>, String> {
    BoundedVec::new(values).map_err(|error| format!("ASSEMBLY_INPUTS_INVALID: {what}: {error}"))
}

/// The topology inputs of `request` over `templates`, or `None` for a plain
/// assembly.
pub async fn read(
    state: &SharedState,
    graph: &str,
    verified: &VerifiedRequestContext,
    asked: Option<&TopologyRequirements>,
    templates: &[TemplateFacts],
) -> Result<Option<TopologyInputs>, String> {
    let Some(asked) = asked else {
        return Ok(None);
    };
    let core = graph_core(state, graph, verified).await?;
    let tasks: Vec<String> = asked.task_classes.iter().cloned().collect();
    let classes: Vec<String> = templates
        .iter()
        .filter_map(|template| template.topology.as_ref())
        .map(|facts| facts.class_iri.clone())
        .collect();
    // In-process OWL completion over the composed schema: CPU work.
    let entailed = medulla_kernel::kernel::dispatch_support::spawn_blocking(move || {
        topology_schema::entail(&core, &tasks, &classes)
    })
    .await
    .map_err(|error| format!("topology entailment task failed: {error}"))??;
    let headroom = capacity_premise::headroom(state, verified, graph, &asked.capacity).await?;
    Ok(Some(TopologyInputs {
        schema_digest: entailed.schema_digest,
        admissions: bounded(entailed.admissions, "admissions")?,
        verify_required_by: bounded(entailed.verify_required_by, "verify_required_by")?,
        headroom: bounded(headroom, "headroom")?,
    }))
}
