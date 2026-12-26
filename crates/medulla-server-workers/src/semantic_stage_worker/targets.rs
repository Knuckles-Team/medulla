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
        medulla_persistence_state_stores::graph_source_binding_store::shared_graph_source_binding_store(state)?;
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

#[cfg(test)]
mod tests {
    use super::*;

    /// A row whose tenant the deployment does not serve is not a target of the pass and is
    /// returned for the `tenant_foreign` refusal count; a deployment that names no served
    /// tenant serves every row.
    // spec: MEDULLA-FEDERATED-QUERY-R756.6
    #[test]
    fn a_foreign_tenant_row_is_not_a_target_of_the_served_tenant() {
        let dir = tempfile::tempdir().unwrap();
        let persist = dir.path().to_string_lossy().into_owned();
        let mut state = medulla_server_api::state::ServerState::new_for_test(
            "unit-test-secret",
            medulla_server_api::state::ServerState::test_isolation("unit-agent"),
        );
        state.persist_dir = Some(persist.clone());
        let selector = GraphTextPropertyRef {
            graph_id: "unit-graph".to_string(),
            type_id: "Bookmark".to_string(),
            property_id: "text".to_string(),
        };
        let selector_json = serde_json::to_string(&selector).unwrap();
        {
            let store =
                medulla_persistence_state_stores::graph_source_binding_store::GraphSourceBindingStore::open(
                    &persist,
                )
                .unwrap();
            store.put("tenant-a", "binding-a", &selector_json).unwrap();
            store.put("tenant-b", "binding-b", &selector_json).unwrap();
        }

        // The deployment names tenant-a: the tenant-b row is returned for the refusal count and
        // is not a target of the pass.
        let (targets, foreign) = read_targets(&state, Some("tenant-a")).unwrap();
        assert_eq!(
            foreign,
            vec![TargetBinding {
                tenant: "tenant-b".to_string(),
                binding_id: "binding-b".to_string(),
                selector,
            }],
            "the foreign row is returned for the tenant_foreign refusal"
        );
        assert_eq!(targets.len(), 1, "one graph is served");
        assert_eq!(targets[0].graph, "unit-graph");
        assert_eq!(
            targets[0].bindings.len(),
            1,
            "only the served tenant is a target"
        );
        assert_eq!(targets[0].bindings[0].tenant, "tenant-a");

        // A deployment that names no served tenant serves every row.
        let (targets, foreign) = read_targets(&state, None).unwrap();
        assert!(
            foreign.is_empty(),
            "no row is foreign without a served tenant"
        );
        let served: Vec<&str> = targets
            .iter()
            .flat_map(|target| target.bindings.iter())
            .map(|binding| binding.tenant.as_str())
            .collect();
        assert_eq!(served, vec!["tenant-a", "tenant-b"]);
    }
}
