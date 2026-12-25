//! Per-tenant memory-budget enforcement: the sweep that keeps resident graph
//! memory inside the configured ceiling.
//!
//! It is the only part of the cost model that MUTATES engine state — every
//! other item in [`super`] measures or estimates — so it owns its own module.
//! The sweep is deliberately three phases: take one census of what is
//! resident, derive the budget that census implies, then reclaim per tenant
//! and per graph. Before the split those phases were one function of
//! cyclomatic 17 / cognitive 42.

use std::collections::HashMap;
use std::sync::Arc;

use tokio::sync::RwLock;

use super::{cost_state, forget_graph_incarnation, tenant_of, CostConfig};
use medulla_core::registry::GraphHandle;
use medulla_server_api::state::ServerState;

/// Enforce the per-tenant memory budgets ONCE (CONCEPT:MEDULLA-KG.compute.lane-v). For every tenant over
/// its effective budget (the smaller of its configured budget and its fair share of the
/// global ceiling), reclaim memory from its COLDEST graphs until it is back under budget.
///
/// A graph leaves memory whole or not at all (MEDULLA-DURABLE-KERNEL-R086.2). One that is in use
/// stays, and the next sweep tries it again.
///
/// "Coldest" = the graph with the fewest nodes goes first, preserving the hot working set.
/// Returns `(nodes_evicted, graphs_evicted)`.
pub async fn enforce_memory_budgets(
    state: &Arc<RwLock<ServerState>>,
    config: CostConfig,
) -> (u64, u64) {
    let census = MemoryCensus::take(state).await;
    let budget = census.effective_budget(&config);
    let mut total_evicted = 0u64;
    let mut total_hibernated = 0u64;
    for (tenant, graphs) in census.per_tenant {
        let resident = census.resident.get(&tenant).copied().unwrap_or(0);
        let (evicted, hibernated) = reclaim_tenant(state, graphs, resident, budget).await;
        total_evicted += evicted;
        total_hibernated += hibernated;
    }
    (total_evicted, total_hibernated)
}

/// One sweep's view of what is resident: every graph's modeled footprint,
/// grouped by the tenant whose budget it counts against.
struct MemoryCensus {
    /// tenant → its graphs, each with the bytes its core currently models.
    per_tenant: HashMap<String, Vec<(GraphHandle, u64)>>,
    /// tenant → the sum of those bytes.
    resident: HashMap<String, u64>,
}

impl MemoryCensus {
    /// Snapshot the registry once, so the rest of the sweep runs without its lock.
    async fn take(state: &Arc<RwLock<ServerState>>) -> Self {
        let entries: Vec<GraphHandle> = {
            let s = state.read().await;
            s.registry
                .all_entries()
                .iter()
                .filter_map(|e| s.registry.handle(&e.name))
                .collect()
        };
        let mut census = Self {
            per_tenant: HashMap::new(),
            resident: HashMap::new(),
        };
        for handle in entries {
            let mem = handle.core.memory_estimate();
            let tenant = tenant_of(&handle.name).to_string();
            *census.resident.entry(tenant.clone()).or_default() += mem;
            census
                .per_tenant
                .entry(tenant)
                .or_default()
                .push((handle, mem));
        }
        census
    }

    /// The budget one tenant is actually held to: the smaller of its configured
    /// budget and its fair share of the global ceiling.
    fn effective_budget(&self, config: &CostConfig) -> u64 {
        let resident = self.resident.values().copied().collect();
        fair_share(config.global_ceiling_bytes, resident).min(config.per_tenant_budget_bytes)
    }
}

/// What each tenant may keep of `ceiling`, so that one hot tenant cannot consume it and starve
/// the others: the ceiling is split evenly, and what a tenant does not need of its part goes to
/// those that need more. While all of them fit together, nobody is held to a part: an engine
/// with room keeps every graph.
///
/// The split is over the tenants' modeled `memory_estimate()` sums, deliberately
/// NOT scaled by `process_rss_bytes()`: real RSS also carries the binary image,
/// allocator arenas, thread stacks and every other subsystem's heap, so scaling
/// by it reclaimed tenants comfortably under budget by any measure of their OWN
/// data (the `fair_cap_protects_small_tenant` regression).
fn fair_share(ceiling: u64, mut resident: Vec<u64>) -> u64 {
    resident.sort_unstable();
    let mut left = ceiling;
    for (served, needed) in resident.iter().enumerate() {
        let share = left / (resident.len() - served) as u64;
        if *needed > share {
            return share.max(1);
        }
        left -= needed;
    }
    ceiling
}

/// Reclaim one tenant's coldest graphs — fewest nodes first, so the hot working
/// set is preserved — until it is back under `budget`. Returns
/// `(nodes_evicted, graphs_hibernated)`.
async fn reclaim_tenant(
    state: &Arc<RwLock<ServerState>>,
    mut graphs: Vec<(GraphHandle, u64)>,
    mut resident: u64,
    budget: u64,
) -> (u64, u64) {
    let mut evicted = 0u64;
    let mut hibernated = 0u64;
    if resident <= budget {
        return (evicted, hibernated);
    }
    graphs.sort_by_key(|(handle, _)| handle.core.node_count());
    for (handle, mem) in graphs {
        if resident <= budget {
            break;
        }
        // The `__commons__` shared graph is never reclaimed for a budget — it is
        // not a tenant's private working set and every agent needs it.
        if handle.name.as_str() == "__commons__" {
            continue;
        }
        if let Some(nodes) = reclaim_graph(state, &handle).await {
            evicted += nodes;
            hibernated += 1;
            resident = resident.saturating_sub(mem);
        }
    }
    (evicted, hibernated)
}

/// Take one graph out of memory under its write lane, and return the nodes it held. `None` when
/// it stays: see [`crate::cold_offload::take_out_of_memory`].
async fn reclaim_graph(state: &Arc<RwLock<ServerState>>, handle: &GraphHandle) -> Option<u64> {
    let _lifecycle_guard =
        medulla_server_api_knob_config::routed_write_coalescer::lock_graph(&handle.name).await;
    let nodes = crate::cold_offload::take_out_of_memory(state, handle).await? as u64;
    cost_state()
        .evicted_total
        .fetch_add(nodes, std::sync::atomic::Ordering::Relaxed);
    let metrics = medulla_kernel::metrics::process();
    metrics.budget_evicted(nodes);
    metrics.budget_hibernated();
    // The marker of a hibernated graph must not outlive its stay in memory.
    forget_graph_incarnation(&handle.name, &handle.incarnation_id);
    Some(nodes)
}

#[cfg(test)]
mod tests {
    use super::fair_share;

    // spec: MEDULLA-DURABLE-KERNEL-R086.17
    #[test]
    fn a_tenant_may_use_what_the_others_leave() {
        // Many small graphs with names of their own leave the room of a large one.
        let mut resident = vec![1; 111];
        resident.push(800);
        assert_eq!(fair_share(1_000, resident.clone()), 1_000);
        resident.push(800);
        assert_eq!(fair_share(1_000, resident), (1_000 - 111) / 2);
        assert_eq!(fair_share(90, vec![10, 50, 60]), 40);
        assert_eq!(fair_share(100, vec![100]), 100);
        assert_eq!(fair_share(1, vec![5, 5]), 1);
        assert_eq!(fair_share(7, Vec::new()), 7);
    }

    // spec: MEDULLA-DURABLE-KERNEL-R086.17
    #[test]
    fn no_tenant_pushes_another_below_an_even_part() {
        // Every mix of small and large tenants, below, at and above the ceiling.
        let needs = [0_u64, 1, 7, 33, 100, 250, 400, 1_000, 5_000];
        for ceiling in [1_u64, 100, 1_000] {
            for a in needs {
                for b in needs {
                    for c in needs {
                        let resident = vec![a, b, c];
                        let share = fair_share(ceiling, resident.clone());
                        assert!(share >= (ceiling / 3).max(1), "{ceiling} {resident:?}");
                        let kept: u64 = resident.iter().map(|need| share.min(*need)).sum();
                        // The one byte a tenant always keeps is more than a third of a ceiling of 1.
                        assert!(kept <= ceiling.max(3), "{ceiling} {resident:?}");
                    }
                }
            }
        }
        // The room a tenant used while the others were small is given back when they grow.
        assert_eq!(fair_share(1_000, vec![900, 50]), 1_000);
        assert_eq!(fair_share(1_000, vec![900, 400]), 600);
        assert_eq!(fair_share(1_000, vec![900, 900]), 500);
    }
}
