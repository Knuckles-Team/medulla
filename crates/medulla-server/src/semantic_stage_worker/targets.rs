//! The targets of one pass of the engine's semantic stage worker (MEDULLA-FEDERATED-QUERY-R756.6).
//!
//! The worker keeps no state outside the durable outbox, the stage rows and the owner table
//! `graph_source_bindings`. Its targets are read from that table at the start of every pass, so a
//! restarted engine reaches every graph-sourced binding without a registration step.

use std::collections::BTreeMap;

use medulla_index_types::semantic_index::GraphTextPropertyRef;
use medulla_server_api::state::ServerState;

/// One binding the worker serves.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TargetBinding {
    /// The tenant scope the binding is owned under.
    pub tenant: String,
    /// The binding id, unique within the tenant.
    pub binding_id: String,
    /// The graph text property the binding is built from.
    pub selector: GraphTextPropertyRef,
}

/// The bindings built from one graph. The graph's source-dirty outbox is one stream, so the
/// bindings of a graph are served together: a wakeup is claimed once and admitted into each.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Target {
    /// The graph name.
    pub graph: String,
    /// The graph's bindings, ordered by tenant then binding id.
    pub bindings: Vec<TargetBinding>,
}

/// Every graph-sourced binding of the owner table, grouped by graph. A row whose tenant is not
/// `served_tenant` (when the deployment names one) is skipped and returned in the second value:
/// the caller counts it `SEMANTIC_WORKER_STAGE_FAILED` with the reason `tenant_foreign`.
pub fn read_targets(
    state: &ServerState,
    served_tenant: Option<&str>,
) -> Result<(Vec<Target>, Vec<TargetBinding>), String> {
    let store =
        medulla_persistence::graph_source_binding_store::shared_graph_source_binding_store(state)?;
    let mut by_graph: BTreeMap<String, Vec<TargetBinding>> = BTreeMap::new();
    let mut foreign = Vec::new();
    for row in store.list()? {
        let selector: GraphTextPropertyRef = serde_json::from_str(&row.selector_json)
            .map_err(|_| "a stored graph source selector is unreadable".to_string())?;
        let binding = TargetBinding {
            tenant: row.tenant,
            binding_id: row.binding_id,
            selector,
        };
        if served_tenant.is_some_and(|served| served != binding.tenant) {
            foreign.push(binding);
            continue;
        }
        by_graph
            .entry(binding.selector.graph_id.clone())
            .or_default()
            .push(binding);
    }
    let targets = by_graph
        .into_iter()
        .map(|(graph, bindings)| Target { graph, bindings })
        .collect();
    Ok((targets, foreign))
}
