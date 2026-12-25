//! The marker of a graph that a knowledge-bundle import still writes (MEDULLA-DURABLE-KERNEL-R877.3).

use std::sync::Arc;

use crate::AsRedb;
use medulla_server_api::state::ServerState;
use tokio::sync::RwLock;

/// End the `importing` state of `graph_name`: clear the marker on its durable registry row, then
/// on its registry entry, so the graph answers reads again. The durable row goes first: a crash
/// between the two leaves the graph hidden, never half-visible.
pub async fn clear(state: &Arc<RwLock<ServerState>>, graph_name: &str) -> Result<(), String> {
    let backend = state.read().await.persistence.clone();
    let Some(backend) = backend else {
        return Err(
            "ENGINE_UNAVAILABLE: ending an import requires durable persistence".to_string(),
        );
    };
    if let Some(redb) = backend.as_redb() {
        redb.set_graph_importing(&medulla_kernel::persist::sanitize(graph_name), None)
            .await?;
    }
    state.write().await.registry.set_importing(graph_name, None);
    Ok(())
}
