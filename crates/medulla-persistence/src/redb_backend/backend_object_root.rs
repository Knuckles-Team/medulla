//! The object-store root of a [`RedbBackend`]
//! (MEDULLA-OBJECT-STORAGE-BACKEND-R002, R003).
//!
//! With an [`ObjectStoreBackend`] attached, every shard publishes each fresh
//! commit to the root at the one commit chokepoint, before the commit is final
//! and before the caller is acked (`Shard::commit_batch`). A lost publish fence
//! fails the commit and rolls the local write back. The graphs the root holds
//! are restored into this store at open.
use super::*;
use medulla_protocol_types_result_contract::support_04::GraphType;
use medulla_storage_recovery::object::fetch::CommitName;
use tokio::sync::oneshot;

#[cfg(feature = "object-store")]
use crate::object_store_backend::{ObjectRoot, ObjectStoreBackend};

impl RedbBackend {
    /// Attach the object-store backend whose root this store publishes to: every
    /// shard's commit chokepoint publishes through it. Set once at startup, after
    /// the restore and before the backend is shared. While `hold` holds the engine, nothing is
    /// written to the root.
    #[cfg(feature = "object-store")]
    pub fn attach_object_store(
        &mut self,
        backend: Arc<ObjectStoreBackend>,
        hold: Arc<medulla_direct_state::hold::EngineHold>,
    ) -> Result<(), String> {
        let root = Arc::new(ObjectRoot::new(backend, hold)?);
        #[cfg(feature = "security")]
        let publishers = self
            .shards
            .iter()
            .map(|writer| (writer.shard.clone(), writer.cipher.clone()));
        #[cfg(not(feature = "security"))]
        let publishers = self.shards.iter().map(|writer| (writer.shard.clone(), ()));
        crate::object_store_backend::attach_shard_publishers(&root, publishers)?;
        self.object_root = Some(root);
        Ok(())
    }

    /// What the configured object root has that this store does not, one sentence for each graph
    /// (`MEDULLA-DURABLE-KERNEL-R862.26`). A held engine is released only when there is nothing:
    /// then no other engine published since the store was copied, and with `take_over` the engine
    /// record keeps the version of each root that this store is past, for the first commit after
    /// the release.
    pub async fn object_root_moved(&self, take_over: bool) -> Result<Vec<String>, String> {
        #[cfg(feature = "object-store")]
        if let Some(root) = self.object_root.clone() {
            let read = Arc::clone(&root);
            let heads = tokio::task::spawn_blocking(move || read.heads())
                .await
                .map_err(|error| format!("read the object root: {error}"))??;
            let hold = root.hold();
            let found = crate::object_store_backend::compare_with_root(self, hold, &heads).await?;
            if take_over && found.moved.is_empty() {
                hold.take_roots_over(found.behind)?;
            }
            return Ok(found.moved);
        }
        let _ = take_over;
        Ok(Vec::new())
    }

    /// The id of the key that seals this store's values; `None` with at-rest
    /// encryption off. A root written here records it, and a restore into a
    /// store that lacks the key refuses.
    pub fn seal_key_id(&self) -> Result<Option<String>, String> {
        #[cfg(feature = "security")]
        {
            let mut ids = self.shards.iter().map(|writer| {
                writer
                    .cipher
                    .as_ref()
                    .map(|cipher| cipher.key_ref().id.clone())
            });
            let first = ids.next().flatten();
            if ids.any(|id| id != first) {
                return Err("encryption key reference differs between durable shards".to_string());
            }
            Ok(first)
        }
        #[cfg(not(feature = "security"))]
        Ok(None)
    }

    /// A graph's durable name, type and local graph version; `None` when the
    /// graph has no catalog row.
    pub fn graph_identity(
        &self,
        graph_fname: &str,
    ) -> Result<Option<(String, GraphType, u64)>, String> {
        let shard = self
            .shard_for(graph_fname)
            .shard
            .upgrade()
            .ok_or_else(|| "redb writer thread is gone".to_string())?;
        let Some((name, graph_type)) =
            medulla_store::redb_store::store_read::read_graph_identity(&shard, graph_fname)?
        else {
            return Ok(None);
        };
        let version = medulla_store::redb_store::store_read::read_mutation_graph_version(
            &shard,
            graph_fname,
        )?;
        Ok(Some((name, graph_type, version)))
    }

    /// Record a graph under its name, type and owning tenant, as the root names them. A graph that
    /// already has a catalog row of the same name and type keeps it, and takes `incarnation` when
    /// the root names one; a graph of another recorded owner is refused.
    pub async fn register_owned_graph(
        &self,
        graph_fname: &str,
        name: &str,
        graph_type: GraphType,
        owner: Option<String>,
        incarnation: Option<String>,
    ) -> Result<(), String> {
        let (done, rx) = oneshot::channel();
        let cmd = Cmd::RegisterGraph {
            graph: graph_fname.to_string(),
            name: name.to_string(),
            graph_type,
            owner,
            incarnation,
            done,
        }
        .held();
        let tx = self.shard_for(graph_fname).tx.clone();
        tokio::task::spawn_blocking(move || tx.send(cmd).map_err(|_| ()))
            .await
            .map_err(|e| format!("redb register_graph join error: {e}"))?
            .map_err(|_| "redb writer thread is gone".to_string())?;
        match rx.await {
            Ok(res) => res,
            Err(_) => Err("redb writer dropped register_graph completion".to_string()),
        }
    }

    /// The tenant a graph's catalog row records as its owner; `None` when the graph has no row
    /// or its type records no owner.
    pub fn graph_owner(&self, graph_fname: &str) -> Result<Option<String>, String> {
        Ok(self
            .graph_catalog(graph_fname)?
            .and_then(|record| record.owner))
    }

    /// The storage key and the name of every graph that has a catalog row.
    pub fn stored_graphs(&self) -> Result<Vec<(String, String)>, String> {
        let mut graphs = Vec::new();
        for writer in &self.shards {
            let shard = writer
                .shard
                .upgrade()
                .ok_or_else(|| "redb writer thread is gone".to_string())?;
            let rows = medulla_store_apply::redb_store::dump::read_all_graph_meta(&shard)?;
            graphs.extend(rows.into_iter().map(|row| (row.0, row.1)));
        }
        Ok(graphs)
    }

    /// The incarnation a graph's catalog row records; `None` when the graph has no row.
    pub fn graph_incarnation(&self, graph_fname: &str) -> Result<Option<String>, String> {
        Ok(self
            .graph_catalog(graph_fname)?
            .map(|record| record.incarnation_id))
    }

    fn graph_catalog(
        &self,
        graph_fname: &str,
    ) -> Result<Option<medulla_store::redb_store::store_read::GraphMetaRecord>, String> {
        let shard = self
            .shard_for(graph_fname)
            .shard
            .upgrade()
            .ok_or_else(|| "redb writer thread is gone".to_string())?;
        medulla_store::redb_store::store_read::read_graph_meta_record(&shard, graph_fname)
    }

    /// Restore one graph's rows from the root's row pages and install the graph
    /// version they stand for, with the commit that left it; see [`Cmd::RestoreGraphRows`].
    pub async fn restore_graph_rows(
        &self,
        graph_fname: &str,
        nodes: Vec<(String, Vec<u8>)>,
        edges: Vec<(String, String, Vec<u8>)>,
        tables: Vec<medulla_storage_recovery::tables::TableRows>,
        stands_for: (u64, CommitName),
    ) -> Result<(), String> {
        let (done, rx) = oneshot::channel();
        let cmd = Cmd::RestoreGraphRows {
            graph: graph_fname.to_string(),
            nodes,
            edges,
            tables,
            stands_for,
            done,
        };
        self.enqueue(graph_fname, cmd, "restore_graph_rows").await?;
        rx.await
            .map_err(|_| "redb writer dropped restore_graph_rows completion".to_string())?
    }

    /// The commit that left the graph at `version`; see
    /// [`medulla_store::redb_store::store_read::read_commit_at`].
    pub async fn commit_at(&self, graph_fname: &str, version: u64) -> Result<CommitName, String> {
        let graph = graph_fname.to_string();
        self.read_snapshot(graph_fname, move |shard, _crypto| {
            medulla_store::redb_store::store_read::read_commit_at(shard, &graph, version)
        })
        .await
    }

    /// Whether this store has the commit `published` of the root, at `version`; see
    /// [`medulla_store::redb_store::store_read::holds_published_commit`].
    #[cfg(feature = "object-store")]
    pub(crate) async fn holds_published_commit(
        &self,
        graph_fname: &str,
        version: u64,
        published: &CommitName,
    ) -> Result<bool, String> {
        let (graph, published) = (graph_fname.to_string(), published.clone());
        self.read_snapshot(graph_fname, move |shard, _crypto| {
            medulla_store::redb_store::store_read::holds_published_commit(
                shard, &graph, version, &published,
            )
        })
        .await
    }

    /// One maintenance write to the graph under the id `op_id`, which counts its version on by one.
    #[cfg(all(test, feature = "object-store"))]
    pub(crate) fn bump_version_as(&self, graph_fname: &str, op_id: &str) -> Result<(), String> {
        use medulla_store::redb_store::shard::ShardWrite;
        let shard = self
            .shard_for(graph_fname)
            .shard
            .upgrade()
            .ok_or_else(|| "redb writer thread is gone".to_string())?;
        let members = shard.graph_members(&[graph_fname])?;
        let (group, batches) = shard.admit_maintenance(&members, op_id)?;
        ShardWrite::open(&shard, &group, &members, &batches)?.finish()?;
        shard.commit_drain(group, &batches, 5)
    }

    /// Replay one published drain of graph methods, `published` in the root; see
    /// [`Cmd::ReplayDrain`].
    pub async fn replay_drain(
        &self,
        graph_fname: &str,
        published: &str,
        methods: Vec<medulla_protocol_types::protocol::Method>,
    ) -> Result<(), String> {
        let (done, rx) = oneshot::channel();
        let cmd = Cmd::ReplayDrain {
            graph: graph_fname.to_string(),
            published: published.to_string(),
            methods,
            done,
        };
        self.enqueue(graph_fname, cmd, "replay_drain").await?;
        rx.await
            .map_err(|_| "redb writer dropped replay_drain completion".to_string())?
    }

    /// Replay one published maintenance version bump, `published` in the root; see
    /// [`Cmd::ReplayVersionBump`].
    pub async fn replay_version_bump(
        &self,
        graph_fname: &str,
        published: &str,
    ) -> Result<(), String> {
        let (done, rx) = oneshot::channel();
        let cmd = Cmd::ReplayVersionBump {
            graph: graph_fname.to_string(),
            published: published.to_string(),
            done,
        };
        self.enqueue(graph_fname, cmd, "replay_version_bump")
            .await?;
        rx.await
            .map_err(|_| "redb writer dropped replay_version_bump completion".to_string())?
    }
}
