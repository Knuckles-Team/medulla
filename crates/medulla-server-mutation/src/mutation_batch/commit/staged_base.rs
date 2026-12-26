//! The graph a staged commit is built from, and what holds when it commits
//! (MEDULLA-DURABLE-KERNEL-R879.7).
//!
//! The rows of a staged commit are built from a copy of the graph, without the graph lock. The
//! commit compares the graph with that copy under the lock: it writes nothing that was derived
//! from a row which has changed since, and it judges the rights of its writer as they stand then.

use std::sync::Arc;

use medulla_graph_core::graph::{ChangedRows, GraphCore, GraphSnapshot};
use medulla_kernel::graph_delta::GraphRowDelta;
use medulla_server_api::api::persistence::PersistenceBackend;
use medulla_server_api::state::ServerState;
use medulla_server_api_knob_config::caller_rows::{EngineRows, StatementCaller, StatementWriter};
use tokio::sync::RwLock;

/// Why a staged commit wrote nothing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StagedCommitError {
    /// The graph has changed since the copy the rows were built from.
    GraphChanged,
    /// A refusal, or a fault.
    Refused(String),
}

impl From<String> for StagedCommitError {
    fn from(refusal: String) -> Self {
        Self::Refused(refusal)
    }
}

impl From<&str> for StagedCommitError {
    fn from(refusal: &str) -> Self {
        Self::Refused(refusal.to_string())
    }
}

impl std::fmt::Display for StagedCommitError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::GraphChanged => write!(
                f,
                "{}: the graph has changed since the import read it and nothing was written; read the \
                 graph again and import again",
                medulla_types_contract::contract::ServerErrorCode::WriteConflict
            ),
            Self::Refused(refusal) => f.write_str(refusal),
        }
    }
}

/// The complete rows of a graph with the versions they were copied at.
pub struct StagedBase {
    core: Arc<GraphCore>,
    image: Arc<GraphSnapshot>,
    /// The version of `core`; `None` when the rows were read from the store, because memory did
    /// not hold them all.
    serving: Option<u64>,
    stored: Option<u64>,
    policy: u64,
    owner: Option<String>,
}

/// What has changed since the copy, as far as the commit goes on.
pub(super) struct Standing {
    core: Arc<GraphCore>,
    owner: Option<String>,
    /// The writer as it stands now, when rows or rights have changed since the copy.
    writer: Option<StatementWriter>,
    /// The stored version, the version in memory and the revision of the rights it stands for.
    at: (Option<u64>, u64, u64),
}

fn policy_revision(state: &ServerState) -> u64 {
    #[cfg(feature = "security")]
    {
        state.isolation.policy_revision()
    }
    #[cfg(not(feature = "security"))]
    {
        let _ = state;
        0
    }
}

impl StagedBase {
    /// Copy the rows of `graph`, which is open. Each version is read before the rows, so a write
    /// beside the copy counts as a change.
    pub async fn copy(
        state: &RwLock<ServerState>,
        persistence: Option<&Arc<dyn PersistenceBackend>>,
        graph: &str,
    ) -> Result<Self, String> {
        let name = medulla_kernel::persist::sanitize(graph);
        let stored = match persistence {
            Some(persistence) => persistence.read_mutation_graph_version(&name).await?,
            None => None,
        };
        let (core, policy, owner) = {
            let state = state.read().await;
            let entry = state
                .registry
                .get(graph)
                .ok_or_else(|| format!("GRAPH_NOT_FOUND: graph '{graph}' does not exist"))?;
            (
                Arc::clone(&entry.core),
                policy_revision(&state),
                entry.owner.clone(),
            )
        };
        let serving = core.version();
        let (image, whole) = core.snapshot_to_install();
        if whole {
            return Ok(Self {
                core,
                image: Arc::new(image),
                serving: Some(serving),
                stored,
                policy,
                owner,
            });
        }
        let persistence = persistence
            .ok_or_else(|| "a graph that is not in memory needs its store".to_string())?;
        let (image, version) = persistence
            .read_authoritative_graph_snapshot(&name)
            .await?
            .ok_or_else(|| format!("GRAPH_NOT_FOUND: graph '{graph}' has no stored rows"))?;
        Ok(Self {
            core,
            image: Arc::new(image),
            serving: None,
            stored: Some(version),
            policy,
            owner,
        })
    }

    /// The rows of `core`, copied at the stored version `stored`.
    #[cfg(test)]
    pub(super) fn of(core: Arc<GraphCore>, stored: Option<u64>) -> Self {
        Self {
            image: Arc::new(core.snapshot()),
            serving: Some(core.version()),
            core,
            stored,
            policy: 0,
            owner: None,
        }
    }

    /// The copied rows.
    pub fn image(&self) -> &Arc<GraphSnapshot> {
        &self.image
    }

    /// The version the copy counts from.
    pub fn version(&self) -> u64 {
        self.serving.or(self.stored).unwrap_or(0)
    }

    /// Compare the graph with the copy. The answer is final for a caller that holds the lock of the
    /// graph; any other one compares it with [`Standing::is_as`] once it does. `untouched` says
    /// whether the prepared rows hold beside these changes. `rights` gives the writer as it
    /// stands now, and refuses one that may no longer write the graph.
    pub(super) async fn compare(
        &self,
        state: &RwLock<ServerState>,
        persistence: &Arc<dyn PersistenceBackend>,
        graph: &str,
        untouched: &(dyn Fn(&ChangedRows) -> bool + Sync),
        rights: &WriterNow<'_>,
    ) -> Result<Standing, StagedCommitError> {
        let name = medulla_kernel::persist::sanitize(graph);
        let stored = persistence.read_mutation_graph_version(&name).await?;
        let state = state.read().await;
        let at = (stored, self.core.version(), policy_revision(&state));
        // A graph that was deleted, made again or loaded again since has another core.
        let entry = state
            .registry
            .get(graph)
            .filter(|entry| Arc::ptr_eq(&entry.core, &self.core))
            .ok_or(StagedCommitError::GraphChanged)?;
        let same_rows = stored == self.stored
            && self
                .serving
                .is_none_or(|version| version == self.core.version());
        if !same_rows {
            let changed = self
                .serving
                .and_then(|_| self.core.changed_since(&self.image));
            if !changed.is_some_and(|changed| changed.is_empty() || untouched(&changed)) {
                return Err(StagedCommitError::GraphChanged);
            }
        }
        let now = rights(&state)?;
        let owner = entry.owner.clone();
        let judge_again =
            !same_rows || policy_revision(&state) != self.policy || owner != self.owner;
        drop(state);
        let core = if same_rows && !self.core.holds_every_row() {
            let version = self.version();
            Arc::new(GraphCore::from_snapshot((*self.image).clone(), version)?)
        } else {
            Arc::clone(&self.core)
        };
        Ok(Standing {
            core,
            owner,
            writer: judge_again.then_some(now),
            at,
        })
    }
}

/// Gives the writer of a staged commit from the current state of the server.
pub type WriterNow<'a> = dyn Fn(&ServerState) -> Result<StatementWriter, String> + Send + Sync + 'a;

impl Standing {
    /// Whether what was judged against `earlier` holds here as well: rows, rights and owner are
    /// the same.
    pub(super) fn is_as(&self, earlier: &Self) -> bool {
        self.at == earlier.at
            && self.owner == earlier.owner
            && Arc::ptr_eq(&self.core, &earlier.core)
    }

    /// The stored rows the commit is judged against.
    pub(super) fn rows(&self) -> &GraphCore {
        &self.core
    }

    /// Judge the removal of the whole content of `graph` by the rights as they stand now.
    pub(super) fn judge_clear(&self, graph: &str) -> Result<(), String> {
        self.judge(graph, |writer| {
            writer.admit_clear(&self.core, graph, self.owner.as_deref())
        })
    }

    /// Judge the rows of one segment by the rights as they stand now.
    pub(super) fn judge_rows(&self, graph: &str, rows: &GraphRowDelta) -> Result<(), String> {
        self.judge(graph, |writer| {
            writer.refuse_changed_rows(&self.core, rows.operations(), EngineRows::Nothing)
        })
    }

    fn judge(
        &self,
        graph: &str,
        rule: impl Fn(&medulla_server_api_knob_config::caller_rows::RowWriter<'_>) -> Result<(), String>,
    ) -> Result<(), String> {
        let Some(writer) = &self.writer else {
            return Ok(());
        };
        if let StatementCaller::System = writer.caller(&self.core, graph, self.owner.as_deref())? {
            return Ok(());
        }
        let writer = writer.authority.row_writer().ok_or_else(|| {
            "ACCESS_DENIED: a write statement requires a verified caller".to_string()
        })?;
        rule(&writer)
    }
}
