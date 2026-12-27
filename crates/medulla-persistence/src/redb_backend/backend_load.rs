use super::*;
use medulla_protocol_types_result_contract::support_04::GraphType;
use medulla_server_api::state::ServerState;
use medulla_store_apply::redb_store::dump::read_all_dumps;
use medulla_store_apply::redb_store::dump::read_all_graph_meta;

impl RedbBackend {
    /// Reconstruct every graph from the redb store into the registry. The actual
    /// DB read runs on the owner thread (via the `Load` command) because redb holds
    /// an exclusive per-process file lock; this rebuilds each `GraphCore` from the
    /// returned dumps via the SAME `add_node`/`add_edge` calls the WAL replay uses.
    pub(super) async fn load_into(
        &self,
        state: &Arc<RwLock<ServerState>>,
    ) -> Result<usize, String> {
        let dumps = self.load_graph_dumps().await?;
        let mut count = 0usize;
        for dump in dumps {
            if let Some(core) = self.load_graph_core(state, &dump).await {
                restore_graph_dump(&core, dump)?;
                count += 1;
            }
        }
        self.load_importing_flags(state).await?;
        Ok(count)
    }

    /// Put the durable import marker of every registry row onto its registry entry. Runs inside
    /// startup load, before the server answers a request, so a graph a crash left `importing`
    /// is hidden by `check_graph_access` before any recovery pass runs
    /// (MEDULLA-DURABLE-KERNEL-R877.3).
    async fn load_importing_flags(&self, state: &Arc<RwLock<ServerState>>) -> Result<(), String> {
        let mut tasks = Vec::with_capacity(self.shards.len());
        for writer in &self.shards {
            let shard = writer
                .shard
                .upgrade()
                .ok_or_else(|| "redb writer thread is gone".to_string())?;
            tasks
                .push(move || medulla_store_apply::redb_store::dump::read_importing_graphs(&shard));
        }
        let rows = join_blocking_in_order(tasks).await?;
        let mut s = state.write().await;
        for (graph, import_id) in rows.into_iter().flatten() {
            s.registry.set_importing(&graph, Some(import_id));
        }
        Ok(())
    }

    // PARALLEL cross-shard read fan-out (CONCEPT:AU-KG.backend.roadmap-f-parallel-cross,
    // roadmap F). Every shard captures its MVCC snapshot on the blocking pool before
    // this function awaits, so independent shard reads overlap without using a writer
    // thread or forcing a group commit.
    async fn load_graph_dumps(&self) -> Result<Vec<GraphDump>, String> {
        let mut tasks = Vec::with_capacity(self.shards.len());
        for writer in &self.shards {
            let shard = writer
                .shard
                .upgrade()
                .ok_or_else(|| "redb writer thread is gone".to_string())?;
            #[cfg(feature = "security")]
            let cipher = writer.cipher.clone();
            tasks.push(move || {
                #[cfg(feature = "security")]
                let crypto = medulla_store::redb_store::DurableCrypto::new(cipher.as_ref());
                #[cfg(not(feature = "security"))]
                let crypto = medulla_store::redb_store::DurableCrypto::none();
                read_all_dumps(&shard, crypto)
            });
        }
        Ok(join_blocking_in_order(tasks)
            .await?
            .into_iter()
            .flatten()
            .collect())
    }

    async fn load_graph_core(
        &self,
        state: &Arc<RwLock<ServerState>>,
        dump: &GraphDump,
    ) -> Option<Arc<GraphCore>> {
        let mut s = state.write().await;
        if !s.registry.exists(&dump.name) {
            let _ = s.registry.create_graph_with_incarnation(
                &dump.name,
                dump.graph_type,
                None,
                dump.incarnation_id.clone(),
                dump.source_snapshot_version,
            );
        }
        s.registry
            .get_mut(&dump.name)
            .map(|entry| entry.core.clone())
    }

    /// Populate the registry's CATALOG from every shard's `graph_meta` table ONLY
    /// (CONCEPT:MEDULLA-KG.sharding.lazy-graph-catalog, DIST-P2-3) — NO node/edge/ledger/semantic row is
    /// read. Mirrors `load_into`'s parallel cross-shard fan-out (each shard's
    /// cheap meta scan runs concurrently on the blocking pool) but with a vastly
    /// smaller per-shard read: one small `{name, graph_type}` table instead of
    /// four. Catalog rows are registered through the registry's `DashMap`, but
    /// startup also has to reconcile the synthetic `__commons__` placeholder
    /// seeded by `GraphRegistry::new` with its durable incarnation. Take one
    /// bounded write lock for that reconciliation, then retain a shared lock
    /// for the bulk catalog scan rather than leaving an empty resident core that
    /// would shadow lazy materialization after restart.
    pub(super) async fn load_catalog_into(
        &self,
        state: &Arc<RwLock<ServerState>>,
    ) -> Result<usize, String> {
        // Write-new half of the one-time graph_meta migration, before the read
        // below. A store written by a pre-versioned build has rows the current
        // record cannot decode; `read_all_graph_meta` can now READ them via the
        // legacy fallback, but leaving them on disk in the old shape would mean
        // taking that path on every subsequent open. Converting here makes the
        // fallback genuinely one-time (and is a no-op on an already-current
        // store, so it costs one read pass per shard at startup and nothing else).
        let mut upgrade_tasks = Vec::with_capacity(self.shards.len());
        for writer in &self.shards {
            let shard = writer
                .shard
                .upgrade()
                .ok_or_else(|| "redb writer thread is gone".to_string())?;
            upgrade_tasks.push(move || {
                medulla_store_apply::redb_store::dump::upgrade_legacy_graph_meta(&shard)
            });
        }
        let upgraded: usize = join_blocking_in_order(upgrade_tasks)
            .await?
            .into_iter()
            .sum();
        if upgraded > 0 {
            tracing::info!(
                "redb: migrated {upgraded} graph metadata row(s) from the pre-versioned \
                 format to schema v{}",
                medulla_store::redb_store::store_read::graph_meta_schema_version()
            );
        }

        let mut tasks = Vec::with_capacity(self.shards.len());
        for writer in &self.shards {
            let shard = writer
                .shard
                .upgrade()
                .ok_or_else(|| "redb writer thread is gone".to_string())?;
            tasks.push(move || read_all_graph_meta(&shard));
        }
        let rows: Vec<(String, String, GraphType, String, Option<String>)> =
            join_blocking_in_order(tasks)
                .await?
                .into_iter()
                .flatten()
                .collect();

        let count = rows.len();
        if let Some((_, name, graph_type, incarnation_id, _)) =
            rows.iter().find(|(_, name, _, _, _)| name == "__commons__")
        {
            let mut s = state.write().await;
            s.registry.reconcile_bootstrap_catalog_entry(
                name,
                *graph_type,
                None,
                incarnation_id.clone(),
            );
        } else if let Some(commons) = state.read().await.registry.get("__commons__") {
            // A store without the commons holds no row of it: the empty image is complete, and a
            // new node is absent without a look at the store (MEDULLA-DURABLE-KERNEL-R086.16).
            commons.core.mark_bloom_complete();
        }
        let s = state.read().await;
        // MEDULLA-IDENTITY-R765.1: the durable row's recorded owning tenant
        // loads into the registry entry, so a restart never re-derives an
        // owner from a graph name.
        for (_fname, name, graph_type, incarnation_id, owner) in rows {
            s.registry.register_catalog_only_with_incarnation(
                &name,
                graph_type,
                owner,
                incarnation_id,
            );
        }
        drop(s);
        self.load_importing_flags(state).await?;
        Ok(count)
    }

    /// Enqueue one writer command for `graph_fname`.
    ///
    /// When a tenant catalog is attached, the routing-quiesce READ guard is held
    /// across both the shard resolve and the send, so an online reshard cannot flip
    /// the route between the two (no lost or misrouted write). With no catalog —
    /// the default — there is no guard and this is the plain MEDULLA-026 send.
    pub(super) async fn enqueue(
        &self,
        graph_fname: &str,
        cmd: Cmd,
        what: &str,
    ) -> Result<(), String> {
        let routing = if self.catalog.is_some() {
            Some(self.routing_epoch.clone().read_owned().await)
        } else {
            None
        };
        self.shard_for(graph_fname)
            .send_off_reactor(routing, cmd.held(), what)
            .await
    }

    /// Commit one batch that is already bound to this store, through the same writer command,
    /// kernel admission (version expectations, fences, publish) and idempotency as a caller
    /// batch. Only the caller-binding step is skipped; the writer proves the batch's identity is
    /// this store's shard scope and refuses any other
    /// (`BATCH_NOT_BOUND_TO_STORE`). Restore replays archived records through here
    /// (MEDULLA-ENGINE-PARITY-R016.2).
    pub async fn commit_bound_mutation_batch(
        &self,
        graph_fname: &str,
        batch: &medulla_protocol_types::mutation_batch::MutationBatch,
        result_msgpack: Option<&[u8]>,
        committed_at_ms: u64,
    ) -> Result<medulla_protocol_types::mutation_batch::MutationBatchCommit, String> {
        let (done, rx) = tokio::sync::oneshot::channel();
        let cmd = Cmd::MutationBatchCommit {
            payload: Box::new(MutationBatchPayload {
                graph: graph_fname.to_string(),
                batch: batch.clone(),
                authoritative_state_msgpack: None,
                staged_segments: None,
                result_msgpack: result_msgpack.map(ToOwned::to_owned),
                committed_at_ms,
                write_count: super::backend_write_ledger::current_write_count(graph_fname)?,
                audited: true,
                origin_method: None,
                pre_bound: true,
            }),
            done,
        };
        self.enqueue(graph_fname, cmd, "commit_bound_mutation_batch")
            .await?;
        rx.await
            .map_err(|_| "redb writer dropped MutationBatch completion".to_string())?
    }

    /// Fold the waiting changes of a graph into their blocks, in a commit of their own.
    pub(crate) async fn fold_graph(&self, graph_fname: &str) -> Result<(), String> {
        let (done, folded) = std::sync::mpsc::sync_channel(1);
        let graph = graph_fname.to_string();
        let command = Cmd::FoldRows { graph, done };
        self.maintain(graph_fname, command, folded).await
    }

    /// Build the orders, counts and labels of a graph anew from its rows, in a commit of their
    /// own.
    pub async fn rebuild_graph(&self, graph_fname: &str) -> Result<(), String> {
        let (done, built) = std::sync::mpsc::sync_channel(1);
        let graph = graph_fname.to_string();
        let command = Cmd::RebuildRows { graph, done };
        self.maintain(graph_fname, command, built).await
    }

    async fn maintain(
        &self,
        graph_fname: &str,
        command: Cmd,
        reply: std::sync::mpsc::Receiver<Result<(), String>>,
    ) -> Result<(), String> {
        self.enqueue(graph_fname, command, "maintain_graph").await?;
        tokio::task::spawn_blocking(move || {
            medulla_persistence_shardops::writer_reply::await_writer_reply(&reply, "maintain_graph")
        })
        .await
        .map_err(|error| error.to_string())??
    }

    /// Run one typed MVCC read on Tokio's blocking pool. Redb snapshot reads
    /// are independent of the writer channel, but opening a snapshot and
    /// decoding rows are still synchronous work; keeping that shell here makes
    /// every typed adapter off-reactor without hiding its reader-specific
    /// arguments or return type. When a tenant catalog is attached, retain the
    /// routing read guard from shard resolution through the snapshot so an
    /// online reshard cannot flip and purge the selected shard while this read
    /// is waiting for the blocking pool.
    ///
    /// A private helper shared by several `PersistenceBackend` trait method
    /// implementations below (NOT itself a trait method — `PersistenceBackend`
    /// declares no generic methods, so this stays in `RedbBackend`'s own
    /// inherent impl; Rust method resolution finds it from `self.read_snapshot(...)`
    /// regardless of which impl block it lives in).
    pub(super) async fn read_snapshot<T, F>(&self, graph_fname: &str, read: F) -> Result<T, String>
    where
        T: Send + 'static,
        F: for<'a> FnOnce(
                &'a Shard,
                medulla_store::redb_store::DurableCrypto<'a>,
            ) -> Result<T, String>
            + Send
            + 'static,
    {
        let routing_guard = if self.catalog.is_some() {
            Some(self.routing_epoch.clone().read_owned().await)
        } else {
            None
        };
        self.shard_for(graph_fname)
            .read_off_writer(routing_guard, read)
            .await
    }
}

fn restore_graph_dump(core: &GraphCore, dump: GraphDump) -> Result<(), String> {
    // A binary upgrade atomically reconciles the immutable core catalog during
    // decode.  Validate that new core together with the persisted dynamic
    // sources before publishing even the durable watermark: an old attachment
    // that conflicts with a newly-owned core term must make startup fail closed,
    // never expose a partially upgraded graph.
    #[cfg(feature = "shacl")]
    medulla_server_api::schema_compose::validate_and_compose(&dump.schema_sources)?;
    // `GraphRegistry::new` pre-creates `__commons__`, so its fresh projection does
    // not pass through `create_graph_with_incarnation`. Adopt the durable watermark
    // before replaying rows, while leaving an already materialized projection alone.
    if dump.source_snapshot_version > 0 && core.version() == 0 {
        core.adopt_materialized_version(dump.source_snapshot_version)?;
    }
    // Rebuild through the same add_node/add_edge calls used by WAL replay. The
    // durable ledger is a mirror and therefore is intentionally not replayed here.
    core.install_schema_sources(dump.schema_sources);
    for (id, props) in dump.nodes {
        core.add_node(id, props);
    }
    for (src, tgt, props) in dump.edges {
        let _ = core.add_edge(src, tgt, props);
    }
    if !dump.semantic.is_empty() {
        *core.semantic_store.write() =
            medulla_core::registry::load_vectors(&dump.name, &dump.semantic);
    }
    Ok(())
}

#[cfg(all(test, feature = "shacl"))]
mod graph_schema_restart_tests {
    use super::*;

    #[test]
    fn conflicting_binary_core_upgrade_is_an_atomic_restart_refusal() {
        let core = GraphCore::new();
        core.add_node("live".to_string(), vec![1, 2, 3]);
        let before_sources = core.schema_sources();
        let before_version = core.version();

        let mut sources = medulla_graph_schema_sources::GraphSchemaSources::default();
        sources
            .attach_dynamic(
                "admin:old-release".to_string(),
                medulla_graph_schema_sources::GraphSchemaSource::new(
                    medulla_graph_schema_sources::SchemaSourceOrigin::Admin {
                        name: "old-release".to_string(),
                    },
                    None,
                    Some(std::sync::Arc::from(
                        "@prefix owl: <http://www.w3.org/2002/07/owl#> . \
                         @prefix eg: <https://knuckles-team.github.io/ontology/core#> . \
                         eg:Tool a owl:ObjectProperty .",
                    )),
                    0,
                )
                .unwrap(),
            )
            .unwrap();
        let dump = GraphDump {
            kind: medulla_store_apply::redb_store::store_control::GraphDumpKind::DurableReadOnlyMaterialization,
            graph: "g".to_string(),
            name: "g".to_string(),
            graph_type: GraphType::Global,
            incarnation_id: "inc".to_string(),
            source_snapshot_version: 9,
            schema_sources: std::sync::Arc::new(sources),
            nodes: Vec::new(),
            edges: Vec::new(),
            semantic: Vec::new(),
            native: medulla_store_apply::redb_store::store_control::NativeOperationDumpRows::default(),
        };

        let error = restore_graph_dump(&core, dump).unwrap_err();
        assert!(error.contains("SCHEMA_SOURCE_CONFLICT"), "{error}");
        assert!(core.node_properties.contains_key("live"));
        assert_eq!(core.version(), before_version);
        assert_eq!(core.schema_sources(), before_sources);
    }
}
