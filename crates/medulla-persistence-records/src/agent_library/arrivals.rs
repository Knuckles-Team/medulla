//! The wake of the workers that consume the Agent Library's outbox
//! (MEDULLA-DURABLE-KERNEL-R004.5). Every commit of this store passes
//! [`AgentLibraryStore::commit_batch`], which counts the commits that add outbox rows.

use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::Duration;

use medulla_protocol_types::mutation_batch::MutationBatch;
use medulla_server_api::state::ServerState;
use medulla_storage::AgentLibraryOwner;
use medulla_transaction::AdmittedMutation;
use tokio::sync::{watch, RwLock};

use super::{AgentLibraryStateExt, AgentLibraryStore};

impl AgentLibraryStore {
    /// Commit one admitted write and wake the outbox workers when it added rows for them.
    pub(crate) fn commit_batch(
        &self,
        txn: AdmittedMutation<'_, AgentLibraryOwner>,
        batch: &MutationBatch,
    ) -> Result<(), String> {
        self.mutations.commit(txn, batch)?;
        self.commits.fetch_add(1, Ordering::Release);
        if !batch.outbox.is_empty() {
            self.arrivals.send_modify(|commits| *commits += 1);
        }
        Ok(())
    }

    /// The commits made so far. A reader that takes the count before it reads the store knows
    /// from an unchanged count that its answer still stands.
    pub fn commits(&self) -> u64 {
        self.commits.load(Ordering::Acquire)
    }
}

/// The outbox rows a worker has not looked for yet.
pub struct Arrivals(Option<watch::Receiver<u64>>);

impl Arrivals {
    /// From now on. A worker takes this before it looks for rows, so a row that lands while it
    /// looks ends its pause afterwards. The store itself is not held: a shutdown can close it
    /// while a worker pauses.
    pub async fn from_now(state: &Arc<RwLock<ServerState>>) -> Self {
        let store: Option<Arc<AgentLibraryStore>> = state.read().await.agent_library();
        Self(store.map(|store| store.arrivals.subscribe()))
    }

    /// The pause of an idle worker: until a commit has added rows, at most `limit`. The limit
    /// also covers what no commit announces: an expired lease, a due retry, a library that is
    /// not open.
    pub async fn wait(self, limit: Duration) {
        let arrived = async {
            if let Some(mut rows) = self.0 {
                if rows.changed().await.is_ok() {
                    return;
                }
            }
            std::future::pending().await
        };
        let _ = tokio::time::timeout(limit, arrived).await;
    }
}

#[cfg(test)]
mod tests {
    use std::time::Instant;

    use super::*;
    use crate::agent_library::{close_agent_library, seed_agent_for_test, shared_agent_library};

    const LONG: Duration = Duration::from_secs(3_600);

    async fn library(directory: &tempfile::TempDir) -> Arc<RwLock<ServerState>> {
        let mut state = ServerState::new_for_test(
            "arrivals-secret",
            ServerState::test_isolation("arrivals-agent"),
        );
        state.persist_dir = Some(directory.path().to_string_lossy().into_owned());
        let state = Arc::new(RwLock::new(state));
        shared_agent_library(&state).await.unwrap();
        state
    }

    /// MEDULLA-DURABLE-KERNEL-R004.5: rows that land after the worker began to look, before or
    /// during its pause, end the pause. A commit without rows does not.
    // spec: MEDULLA-DURABLE-KERNEL-R004.5
    #[tokio::test]
    async fn a_commit_with_outbox_rows_ends_the_pause_of_an_idle_worker() {
        let directory = tempfile::tempdir().unwrap();
        let state = library(&directory).await;
        let store = shared_agent_library(&state).await.unwrap();

        let before = Arrivals::from_now(&state).await;
        seed_agent_for_test(&store, "tenant-a", "agent-one", 1);
        before.wait(LONG).await;

        let during = Arrivals::from_now(&state).await;
        let (_, seeded) = tokio::join!(during.wait(LONG), async {
            seed_agent_for_test(&store, "tenant-a", "agent-two", 2)
        });
        assert!(!seeded.is_empty());

        let quiet = store.arrivals.subscribe();
        store
            .maintain_control_rows("tenant-a", "arrivals-test", |_| Ok(()))
            .unwrap();
        assert!(!quiet.has_changed().unwrap());
    }

    /// The limit ends a pause without rows, also while no library is open, and a pausing worker
    /// does not keep a library open that a shutdown closes.
    // spec: MEDULLA-DURABLE-KERNEL-R004.5
    #[tokio::test]
    async fn a_pause_ends_at_its_limit_and_holds_no_library() {
        let directory = tempfile::tempdir().unwrap();
        let state = library(&directory).await;
        let limit = Duration::from_millis(20);
        let open = Arrivals::from_now(&state).await;
        assert!(close_agent_library(&state).await);
        for pause in [open, Arrivals::from_now(&state).await] {
            let began = Instant::now();
            pause.wait(limit).await;
            assert!(began.elapsed() >= limit);
        }
    }
}
