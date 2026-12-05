//! The drain of the observer feed (MEDULLA-IDENTITY-R023.16): one task moves the events engine
//! producers queued through `ObserverFeed::try_send` into the tenant observer log, in queue
//! order. An event the log refuses is logged and skipped, so one bad event never stops the
//! drain.

use std::sync::Arc;
use std::time::Duration;

use medulla_server_api::state::ServerState;
use tokio::sync::RwLock;

/// How long the drain waits between passes over an empty queue.
const IDLE: Duration = Duration::from_millis(250);

/// Start the drain task over the shared state's feed and durable backend.
pub fn spawn(state: Arc<RwLock<ServerState>>) {
    medulla_observe::spawn::spawn(
        medulla_observe::registry::tasks::TaskSpec {
            name: "observer-drain".to_string(),
            owner: "server".to_string(),
            kind: medulla_observe::registry::tasks::TaskKind::Maintenance,
        },
        drain_loop(state),
    );
}

async fn drain_loop(state: Arc<RwLock<ServerState>>) {
    use medulla_persistence_object_store_backend::AsRedb;
    loop {
        let (feed, persistence) = {
            let current = state.read().await;
            (current.observer_feed.clone(), current.persistence.clone())
        };
        if let Some(redb) = persistence.as_ref().and_then(|backend| backend.as_redb()) {
            while let Some(queued) = feed.recv_timeout(Duration::ZERO) {
                if let Err(error) = redb.observer_append(&queued.tenant, queued.draft).await {
                    tracing::warn!("observer event not appended: {error}");
                }
            }
        }
        medulla_observe::spawn::idle(IDLE).await;
    }
}
