//! The redb-backed store for spilled incremental view state (MEDULLA-INCREMENTAL-VIEWS-R007.4,
//! R007.4.1).
//!
//! `put` writes the blob to the `MATVIEW_OPERATOR_STATE` row off the caller's thread and
//! releases the manager's pending copy once the row is durable. `get` reads one row.
//!
//! The spill is installed in the process-wide matview manager, which outlives any one engine.
//! It therefore holds the engine's backend weakly: the engine state owns the backend, so the
//! store's file lock is released when that state is dropped, and a restart on the same
//! directory can open it again. After the engine stops, a write is refused with
//! [`SPILL_ENGINE_STOPPED`] and a read returns nothing, so the view recomputes from
//! authoritative state: spilled state is derived data.

use std::sync::{Arc, Weak};

use medulla_persistence::AsRedb;
use medulla_server_api::api::persistence::PersistenceBackend;
use medulla_server_cdc::matview::{self, ViewStateSpill};

/// The code of a spill write refused because the engine that owned the backend has stopped.
pub const SPILL_ENGINE_STOPPED: &str = "VIEW_SPILL_ENGINE_STOPPED";

/// Spills view state into the durable operator-state table.
pub struct RedbViewStateSpill {
    backend: Weak<dyn PersistenceBackend>,
}

impl RedbViewStateSpill {
    /// A spill store over `backend`; it spills nothing when the backend is not redb, and
    /// nothing once the engine that owns `backend` has dropped it.
    pub fn new(backend: &Arc<dyn PersistenceBackend>) -> Self {
        Self {
            backend: Arc::downgrade(backend),
        }
    }

    /// The backend while its engine still owns it, or [`SPILL_ENGINE_STOPPED`].
    fn live_backend(&self) -> Result<Arc<dyn PersistenceBackend>, &'static str> {
        self.backend.upgrade().ok_or(SPILL_ENGINE_STOPPED)
    }
}

impl ViewStateSpill for RedbViewStateSpill {
    fn put(&self, name: &str, bytes: Arc<Vec<u8>>) {
        let backend = match self.live_backend() {
            Ok(backend) => backend,
            Err(code) => {
                tracing::warn!(
                    code,
                    view = %name,
                    "matview spill write refused: the engine has stopped"
                );
                return;
            }
        };
        let Ok(runtime) = tokio::runtime::Handle::try_current() else {
            tracing::warn!(view = %name, "matview spill write skipped: no async runtime");
            return;
        };
        let name = name.to_string();
        runtime.spawn(medulla_server_api::request_scope::task(async move {
            let Some(redb) = backend.as_redb() else {
                return;
            };
            match redb
                .matview_operator_state_put(&name, bytes.as_ref().clone())
                .await
            {
                Ok(()) => matview::manager().spill_acknowledged(&name, &bytes),
                Err(error) => tracing::warn!(view = %name, "matview spill write failed: {error}"),
            }
        }));
    }

    fn get(&self, name: &str) -> Option<Vec<u8>> {
        let backend = self.live_backend().ok()?;
        match backend.as_redb()?.matview_operator_state_get(name) {
            Ok(blob) => blob,
            Err(error) => {
                tracing::warn!(view = %name, "matview spill read failed: {error}");
                None
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use medulla_persistence::redb_backend::RedbBackend;
    use medulla_server_api::state::ServerState;

    fn open(dir: &std::path::Path) -> Result<RedbBackend, String> {
        RedbBackend::open(dir.join("graphs").to_string_lossy().into_owned(), 64)
    }

    // spec: MEDULLA-INCREMENTAL-VIEWS-R007.4.1
    #[tokio::test(flavor = "multi_thread")]
    async fn a_stopped_engine_releases_its_store_and_the_spill_refuses() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("graphs")).unwrap();
        let mut state = medulla_server::seams_install::new_state_for_test(
            "matview-spill-test-secret", // sanitizer:ignore
            ServerState::test_isolation("matview-spill-test-issuer"),
        );
        let backend: Arc<dyn PersistenceBackend> = Arc::new(open(dir.path()).unwrap());
        state.persistence = Some(backend);
        // The spill is built from the state's backend, as the boot reload builds it.
        let spill = RedbViewStateSpill::new(state.persistence.as_ref().unwrap());
        assert!(spill.live_backend().is_ok());

        // The state is the sole owner: dropping it releases the store's file lock.
        drop(state);
        let reopened = open(dir.path()).expect("the same persist directory opens again");

        // The spill of the stopped engine refuses the write with its code and reads nothing,
        // and it holds nothing of the reopened store.
        assert_eq!(spill.live_backend().err(), Some(SPILL_ENGINE_STOPPED));
        spill.put("v", Arc::new(vec![1, 2, 3]));
        assert_eq!(spill.get("v"), None);
        drop(reopened);
    }
}
