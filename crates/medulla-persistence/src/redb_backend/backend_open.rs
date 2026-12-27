use super::*;
use medulla_server_api::api::persistence::PersistenceBackend;
use medulla_store::redb_layout::shard_filename;

type ShardSpec = (usize, String, String);

use medulla_storage::StoreOpenOptions;

fn shard_specs(persist_dir: &str, k: usize) -> Vec<ShardSpec> {
    (0..k)
        .map(|i| {
            let db_path = std::path::Path::new(persist_dir)
                .join(shard_filename(i))
                .to_string_lossy()
                .to_string();
            let thread_name = if k <= 1 {
                "medulla-redb-writer".to_string()
            } else {
                format!("medulla-redb-writer-{i}")
            };
            (i, db_path, thread_name)
        })
        .collect()
}

fn prepare_one_shard(
    i: usize,
    k: usize,
    db_path: String,
    thread_name: String,
    options: StoreOpenOptions,
    crypto: &medulla_kernel::crypto::AtRestConfig,
) -> Result<(PreparedShard, String), String> {
    let bytes_on_disk = std::fs::metadata(&db_path).map(|m| m.len()).ok();
    tracing::info!(
        "redb: opening shard {i}/{k} ({db_path}, {} bytes on disk) ...",
        bytes_on_disk
            .map(|n| n.to_string())
            .unwrap_or_else(|| "new".to_string())
    );
    let started = std::time::Instant::now();
    let result = ShardWriter::prepare(db_path, options, crypto);
    match &result {
        Ok(_) => tracing::info!(
            "redb: shard {i}/{k} open finished in {:?}",
            started.elapsed()
        ),
        Err(error) => tracing::warn!(
            "redb: shard {i}/{k} open FAILED after {:?}: {error}",
            started.elapsed()
        ),
    }
    result.map(|prepared| (prepared, thread_name))
}

fn prepare_shards(
    specs: Vec<ShardSpec>,
    k: usize,
    options: StoreOpenOptions,
    crypto: &medulla_kernel::crypto::AtRestConfig,
) -> Vec<Result<(PreparedShard, String), String>> {
    std::thread::scope(|scope| {
        let mut handles = Vec::with_capacity(specs.len());
        for (i, db_path, thread_name) in specs {
            handles.push(
                scope.spawn(move || prepare_one_shard(i, k, db_path, thread_name, options, crypto)),
            );
        }
        let mut results = Vec::with_capacity(handles.len());
        for handle in handles {
            results.push(
                handle
                    .join()
                    .unwrap_or_else(|_| Err("redb shard-open thread panicked".to_string())),
            );
        }
        results
    })
}

type Sidecars = (
    AdminMutationStore,
    Arc<super::super::node_info_store::NodeInfoStore>,
    Arc<medulla_persistence_auxiliary_stores::cluster_hierarchy_store::ClusterHierarchyStore>,
);

/// Remove only sidecar paths absent before this attempt, after all handles
/// have closed. Kernel close may create a clean marker even on a refused open.
struct SidecarOpenCleanup(Vec<std::path::PathBuf>);

impl SidecarOpenCleanup {
    pub fn new(paths: &[std::path::PathBuf]) -> Self {
        let mut created = Vec::new();
        for path in paths {
            let mut marker = path.as_os_str().to_os_string();
            marker.push(".clean");
            for candidate in [path.clone(), std::path::PathBuf::from(marker)] {
                if matches!(std::fs::symlink_metadata(&candidate), Err(error) if error.kind() == std::io::ErrorKind::NotFound)
                {
                    created.push(candidate);
                }
            }
        }
        Self(created)
    }
}

impl Drop for SidecarOpenCleanup {
    fn drop(&mut self) {
        for path in &self.0 {
            let _ = std::fs::remove_file(path);
        }
    }
}

fn open_sidecars(
    persist_dir: &str,
    admin_path: &std::path::Path,
    crypto: &medulla_kernel::crypto::AtRestConfig,
) -> Result<Sidecars, String> {
    let started = std::time::Instant::now();
    let admin = open_admin_mutations(admin_path, crypto)?;
    let node_info = Arc::new(super::super::node_info_store::NodeInfoStore::open(
        persist_dir,
    )?);
    let hierarchy = Arc::new(
        medulla_persistence_auxiliary_stores::cluster_hierarchy_store::ClusterHierarchyStore::open(
            persist_dir,
        )?,
    );
    tracing::info!("redb: sidecar stores open in {:?}", started.elapsed());
    Ok((admin, node_info, hierarchy))
}

/// Tell the operator of an empty store what it means to fill it without a data key: the key can
/// not be added later (MEDULLA-UNIFIED-DATA-PLANE-R798.3).
#[cfg(feature = "security")]
fn warn_of_a_missing_data_key(
    prepared: &[(PreparedShard, String)],
    crypto: &medulla_kernel::crypto::AtRestConfig,
) -> Result<(), String> {
    if crypto.required() == medulla_kernel::crypto::EncryptionRequiredMode::Off {
        return Ok(());
    }
    for (shard, _) in prepared {
        if !shard.starts_without_a_data_key()? {
            return Ok(());
        }
    }
    tracing::warn!(
        "this store is empty and {} is not set: media records are refused, and the key can not \
         be added once the store holds data. To use media records, stop the server now, set the \
         key and start again.",
        medulla_kernel::crypto::ENCRYPTION_KEY_ENV,
    );
    Ok(())
}

fn spawn_shards(
    prepared: Vec<(PreparedShard, String)>,
    capacity: usize,
    flush_threshold: usize,
    group_commit: &RedbGroupCommitConfig,
) -> Result<Vec<ShardWriter>, String> {
    prepared
        .into_iter()
        .map(|(shard, thread_name)| {
            ShardWriter::spawn(
                shard,
                thread_name,
                capacity,
                flush_threshold,
                group_commit.clone(),
            )
        })
        .collect()
}

impl RedbBackend {
    /// Open (or create) the sharded durable tier under `persist_dir` and spawn one
    /// off-reactor group-commit writer thread per shard (CONCEPT:MEDULLA-KG.backend.sharded-k-way-durable). The shard
    /// count K is auto-sized (`resolve_shard_count`) and reconciled against any
    /// existing current on-disk layout. The exclusive per-file redb lock for every
    /// shard is acquired here at open.
    pub fn open(persist_dir: String, capacity: usize) -> Result<Self, String> {
        let crypto = medulla_kernel::crypto::AtRestConfig::from_env()?;
        Self::open_with_crypto(persist_dir, capacity, &crypto)
    }

    /// [`Self::open`] under an explicit at-rest encryption posture. The composition that
    /// starts the engine resolves the key once, from declared config or the secret store, and
    /// passes it here; the store reads no encryption variable of the process environment.
    pub fn open_with_crypto(
        persist_dir: String,
        capacity: usize,
        crypto: &medulla_kernel::crypto::AtRestConfig,
    ) -> Result<Self, String> {
        Self::open_with_store_options(persist_dir, capacity, StoreOpenOptions::default(), crypto)
    }

    /// [`Self::open`] with explicit store open options and an explicit at-rest encryption
    /// posture: the served engine passes the page-cache bound of the knob
    /// `store.redb_cache_bytes` (MEDULLA-DURABLE-KERNEL-R879.6) and the posture its composition
    /// resolved once.
    pub fn open_with_store_options(
        persist_dir: String,
        capacity: usize,
        options: StoreOpenOptions,
        crypto: &medulla_kernel::crypto::AtRestConfig,
    ) -> Result<Self, String> {
        let backend = Self::open_with_shards_and_config(
            persist_dir.clone(),
            capacity,
            resolve_shard_count(),
            RedbGroupCommitConfig::from_env(),
            options,
            crypto,
        )?;
        match backend.catalog_for_start(&persist_dir) {
            Ok(None) => Ok(backend),
            Ok(Some(catalog)) => Ok(backend.with_catalog(Arc::new(catalog))),
            Err(refusal) => {
                // Close every file, so that the offline commands can read this directory.
                backend.close()?;
                Err(refusal)
            }
        }
    }

    /// Catalog auto-attach gate (CONCEPT:MEDULLA-KG.sharding.r5-feature, R5). At startup attach the durable tenant
    /// catalog to the LIVE routing seam when `MEDULLA_TENANT_CATALOG=1` is set OR a
    /// durable `catalog.redb` already exists (a populated catalog from a prior run must be
    /// honored). When NEITHER holds — the default — NO catalog is attached and routing is
    /// byte-for-byte MEDULLA-026 FNV-1a. An attached-but-EMPTY catalog also routes identically
    /// (`resolve_shard` == `shard_index`), so turning the flag on is a no-op until an
    /// online reshard assigns a placement. A catalog that can not be used, or that is missing
    /// although a graph was moved, refuses the start (MEDULLA-DURABLE-KERNEL-R007.2). Only
    /// [`Self::open`] (the live boot path) calls this; the explicit-K test constructor
    /// [`Self::open_with_shards`] never auto-attaches.
    fn catalog_for_start(
        &self,
        persist_dir: &str,
    ) -> Result<Option<medulla_persistence_shardops::tenant_catalog::TenantCatalog>, String> {
        let wanted = std::env::var("MEDULLA_TENANT_CATALOG")
            .ok()
            .map(|v| {
                let v = v.trim().to_ascii_lowercase();
                v == "1" || v == "true" || v == "yes" || v == "on"
            })
            .unwrap_or(false);
        let mut places = medulla_persistence_shardops::catalog_rebuild::GraphPlaces::default();
        if self.shards.len() > 1 {
            for (index, writer) in self.shards.iter().enumerate() {
                let shard = writer
                    .shard
                    .upgrade()
                    .ok_or_else(|| "redb writer thread is gone".to_string())?;
                let read = shard.control_read()?;
                let graph_meta =
                    read.open_owner_table(medulla_store::redb_store::store_types::GRAPH_META)?;
                places.add_shard(index as u32, &graph_meta)?;
            }
        }
        let catalog = medulla_persistence_shardops::catalog_rebuild::open_for_start(
            std::path::Path::new(persist_dir),
            wanted,
            &places,
            self.shards.len(),
        )?;
        if let Some(catalog) = &catalog {
            tracing::info!(
                "tenant catalog attached (CONCEPT:MEDULLA-KG.sharding.r5-feature) — {} explicit \
                 placement(s) override MEDULLA-026 hash routing",
                catalog.len()
            );
        }
        Ok(catalog)
    }

    /// Open with an EXPLICIT requested shard count (CONCEPT:MEDULLA-KG.backend.sharded-k-way-durable). Used by `open`
    /// (auto-sized K) and by the sharding tests (deterministic K). The requested K is
    /// still reconciled against the on-disk layout so an existing dir's K wins.
    pub fn open_with_shards(
        persist_dir: String,
        capacity: usize,
        requested_k: usize,
    ) -> Result<Self, String> {
        let crypto = medulla_kernel::crypto::AtRestConfig::from_env()?;
        Self::open_with_shards_and_crypto(persist_dir, capacity, requested_k, &crypto)
    }

    /// [`Self::open_with_shards`] under an explicit at-rest encryption posture, so a caller
    /// that fixes the shard count (the sharding and scrub tests) also injects the posture
    /// instead of setting an encryption variable of the process environment.
    pub fn open_with_shards_and_crypto(
        persist_dir: String,
        capacity: usize,
        requested_k: usize,
        crypto: &medulla_kernel::crypto::AtRestConfig,
    ) -> Result<Self, String> {
        Self::open_with_shards_and_config(
            persist_dir,
            capacity,
            requested_k,
            RedbGroupCommitConfig::from_env(),
            StoreOpenOptions::default(),
            crypto,
        )
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn open_with_group_commit_config(
        persist_dir: String,
        capacity: usize,
        group_commit: RedbGroupCommitConfig,
    ) -> Result<Self, String> {
        let crypto = medulla_kernel::crypto::AtRestConfig::from_env()?;
        Self::open_with_shards_and_config(
            persist_dir,
            capacity,
            1,
            group_commit,
            StoreOpenOptions::default(),
            &crypto,
        )
    }

    pub(super) fn open_with_shards_and_config(
        persist_dir: String,
        capacity: usize,
        requested_k: usize,
        group_commit: RedbGroupCommitConfig,
        options: StoreOpenOptions,
        crypto: &medulla_kernel::crypto::AtRestConfig,
    ) -> Result<Self, String> {
        std::fs::create_dir_all(&persist_dir).map_err(|e| e.to_string())?;
        // Serialise startup and refused-open cleanup against competing backend
        // opens. Lock the existing directory inode, avoiding both a new sidecar
        // and recursive acquisition of the engine lifetime's engine.lock.
        // Standalone owner APIs still require their caller's lifetime guard.
        let _startup_lock = medulla_direct_state::durable_directory::lock_directory_exclusive(
            std::path::Path::new(&persist_dir),
        )
        .map_err(|error| format!("redb backend startup directory is locked: {error}"))?;
        // Recovery of staged commits: a spill left by a process that died mid-commit belongs
        // to no commit (the one owner transaction never happened), so it is removed
        // (MEDULLA-DURABLE-KERNEL-R879.3).
        match std::fs::remove_dir_all(std::path::Path::new(&persist_dir).join("staging")) {
            Ok(()) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(format!("cannot clear the staging directory: {error}")),
        }
        let requested_k = medulla_store::redb_layout::validate_shard_count(requested_k)?;
        let k = medulla_store::redb_layout::reconcile_shard_layout(
            std::path::Path::new(&persist_dir),
            requested_k,
        )?;
        if k != requested_k {
            tracing::warn!(
                "redb: persist dir has {k} canonical shard file(s) but K={requested_k} requested; \
                 using the on-disk K (changing it requires an offline migration)"
            );
        }
        let flush_threshold = resolve_flush_threshold(capacity);
        if k > 1 {
            tracing::info!(
                "redb: sharded durable writer — K={k} graph-<n>.redb files, {k} writer threads \
                 (flush_threshold={flush_threshold})"
            );
        }
        let shard_open_start = std::time::Instant::now();
        // The three sidecar stores open on their own thread WHILE the shards
        // open (MEDULLA-DURABLE-KERNEL-R006.1): their fsyncs overlap the shards'
        // instead of trailing them serially.
        let admin_path = std::path::Path::new(&persist_dir).join("admin-mutations.redb");
        let mut cleanup = SidecarOpenCleanup::new(&[
            admin_path.clone(),
            std::path::Path::new(&persist_dir).join("node_info.redb"),
            std::path::Path::new(&persist_dir).join("cluster_hierarchy.redb"),
        ]);
        let (opened, sidecars) = std::thread::scope(|scope| {
            let sidecar_handle = scope.spawn(|| open_sidecars(&persist_dir, &admin_path, crypto));
            let opened = prepare_shards(shard_specs(&persist_dir, k), k, options, crypto);
            let sidecars = sidecar_handle
                .join()
                .unwrap_or_else(|_| Err("redb sidecar-open thread panicked".to_string()));
            (opened, sidecars)
        });
        // Shard preparation is complete and no shard has been written. A
        // refusal from any shard aborts here; cleanup removes newly created
        // sidecar artifacts after all their handles close. Existing stores may
        // refresh their nonauthoritative clean markers. See `CanaryPlan`.
        let mut prepared = Vec::with_capacity(k);
        let mut refusal = None;
        for shard in opened {
            match shard {
                Ok(ready) => prepared.push(ready),
                Err(error) => {
                    refusal.get_or_insert(error);
                }
            }
        }
        if let Some(error) = refusal {
            // Close sidecars before cleanup removes this attempt's artifacts.
            drop(sidecars);
            return Err(error);
        }
        let (admin_mutations, node_info, cluster_hierarchy) = sidecars?;
        #[cfg(feature = "security")]
        warn_of_a_missing_data_key(&prepared, crypto)?;
        medulla_store::redb_layout::finish_shard_layout(std::path::Path::new(&persist_dir))?;
        // PHASE 2: every shard agreed, so commit each decided plan and start each
        // writer thread.
        let shards = spawn_shards(prepared, capacity, flush_threshold, &group_commit)?;
        if k > 1 {
            tracing::info!(
                "redb: all {k} shard(s) open in {:?} (wall clock; ran concurrently)",
                shard_open_start.elapsed()
            );
        }
        cleanup.0.clear();
        Ok(Self {
            shards,
            catalog: None,
            routing_epoch: Arc::new(RwLock::new(())),
            #[cfg(feature = "object-store")]
            object_root: None,
            move_or_backup: Default::default(),
            admin_mutations,
            node_info,
            cluster_hierarchy,
        })
    }
    /// Stop the backend and say whether every file it owns is closed (MEDULLA-DURABLE-KERNEL-R006.9).
    /// After `Ok` the next open in this process finds no lock and repairs nothing.
    pub fn close(&self) -> Result<(), String> {
        PersistenceBackend::shutdown(self);
        let shards = self
            .shards
            .iter()
            .map(|shard| std::path::PathBuf::from(&shard.db_path));
        let directory = std::path::Path::new(&self.shards[0].db_path).parent();
        let side_stores = directory.into_iter().flat_map(|directory| {
            [
                "admin-mutations.redb",
                "node_info.redb",
                "cluster_hierarchy.redb",
            ]
            .map(|name| directory.join(name))
        });
        let open: Vec<String> = shards
            .chain(side_stores)
            .filter_map(|path| {
                let reason = match medulla_storage::store_closed_cleanly(&path) {
                    Ok(true) => return None,
                    Ok(false) => "the file is marked for repair".to_string(),
                    Err(reason) => reason,
                };
                Some(format!("{}: {reason}", path.display()))
            })
            .collect();
        if open.is_empty() {
            return Ok(());
        }
        Err(format!("a store is not closed: {}", open.join("; ")))
    }
}
