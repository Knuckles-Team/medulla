use super::*;
use medulla_persistence_shardops::backup::{fail_bundle, OpenBundle};
use medulla_persistence_shardops::durable_stores;
use medulla_persistence_shardops::refused_check::{Refusal, RefusedCheck};
use medulla_persistence_shardops::writer_reply::await_writer_reply;
use medulla_protocol_types_result_contract::storage_wire::StoreEntry;
use medulla_store::redb_layout::shard_filename;
use std::collections::{BTreeMap, BTreeSet};

type BackupReport = medulla_persistence_shardops::backup::BackupReport;

/// The recovery-coordinator fingerprints taken before a backup starts, plus the
/// shard-0 handle the cross-shard fingerprint is re-read from afterwards.
struct BackupBoundaries {
    admin: [u8; 32],
    shard0: Arc<Shard>,
    xshard: [u8; 32],
}

fn backup_boundaries(backend: &RedbBackend) -> Result<BackupBoundaries, String> {
    let admin = medulla_storage::recovery_store_fingerprint(backend.admin_mutations.kernel())?;
    let shard = backend
        .shard0()
        .shard
        .upgrade()
        .ok_or_else(|| "redb writer thread is gone".to_string())?;
    let xshard = medulla_persistence_shardops::backup::xshard_recovery_fingerprint(&shard)?;
    Ok(BackupBoundaries {
        admin,
        shard0: shard,
        xshard,
    })
}

#[cfg(feature = "security")]
fn record_encryption_key(backend: &RedbBackend, report: &mut BackupReport) -> Result<(), String> {
    let key_ref = backend.shards.iter().find_map(|writer| {
        writer
            .cipher
            .as_ref()
            .map(|cipher| cipher.key_ref().clone())
    });
    if backend.shards.iter().any(|writer| {
        writer
            .cipher
            .as_ref()
            .map(|cipher| Some(cipher.key_ref()) != key_ref.as_ref())
            .unwrap_or(false)
    }) {
        return Err(
            "encryption key reference differs between durable shards; refusing to publish backup"
                .to_string(),
        );
    }
    if let Some(key_ref) = key_ref {
        report.encryption_key_id = Some(key_ref.id);
        report.encryption_key_version = Some(key_ref.version);
    }
    Ok(())
}

fn copy_shards(
    backend: &RedbBackend,
    dst_dir: &std::path::Path,
    report: &mut BackupReport,
) -> Result<(), String> {
    for (i, writer) in backend.shards.iter().enumerate() {
        let shard = writer
            .shard
            .upgrade()
            .ok_or_else(|| "redb writer thread is gone".to_string())?;
        let dst_path = dst_dir.join(shard_filename(i));
        let snapshot = folded_snapshot(writer, &shard)?;
        let counts =
            medulla_persistence_shardops::backup::write_bundle_shard(&shard, &snapshot, &dst_path)?;
        report.add_shard(counts);
    }
    Ok(())
}

/// The state of one shard without a value that an earlier write replaced. Each graph is folded in a
/// turn of its own first, so the last turn holds other writers up only for what came since.
fn folded_snapshot(
    writer: &ShardWriter,
    shard: &medulla_store::redb_store::Shard,
) -> Result<medulla_storage::CopySnapshot, String> {
    let crypto = medulla_store::redb_store::DurableCrypto::new(writer.cipher.as_ref());
    for graph in medulla_store_apply::redb_store::scrub::graphs_to_fold(shard, crypto)? {
        let (done, folded) = std::sync::mpsc::sync_channel(1);
        let command = Cmd::FoldRows {
            graph: graph.clone(),
            done,
        };
        writer
            .tx
            .send(command)
            .map_err(|_| "redb writer thread is gone".to_string())?;
        if let Err(error) = await_writer_reply(&folded, "fold_rows")? {
            tracing::error!(graph = %graph, "backup: the graph was not folded: {error}");
        }
    }
    let (done, snapshot) = std::sync::mpsc::sync_channel(1);
    writer
        .tx
        .send(Cmd::FoldedSnapshot { done })
        .map_err(|_| "redb writer thread is gone".to_string())?;
    await_writer_reply(&snapshot, "folded_snapshot")?
}

fn copy_owned_stores(
    backend: &RedbBackend,
    dst_dir: &std::path::Path,
    extra_stores: &[&dyn medulla_server_api::api::persistence::BundledStoreSource],
    report: &mut BackupReport,
) -> Result<(), String> {
    report.admin_mutations = medulla_storage::backup_recovery_store(
        backend.admin_mutations.kernel(),
        &dst_dir.join(medulla_persistence_shardops::backup::ADMIN_MUTATIONS_FILE),
    )?;
    let node_info = backend.node_info();
    let catalog = backend.catalog.clone();
    let mut owned: Vec<&dyn medulla_server_api::api::persistence::BundledStoreSource> =
        vec![node_info.as_ref()];
    if let Some(catalog) = catalog.as_deref() {
        owned.push(catalog);
    }
    for store in owned.into_iter().chain(extra_stores.iter().copied()) {
        copy_store(store, dst_dir, report)?;
    }
    Ok(())
}

fn copy_store(
    store: &dyn medulla_server_api::api::persistence::BundledStoreSource,
    dst_dir: &std::path::Path,
    report: &mut BackupReport,
) -> Result<(), String> {
    if !store.is_durable() {
        return Ok(());
    }
    let name = store.file_name();
    if !medulla_persistence_shardops::durable_stores::is_bundled(name) {
        return Err(format!(
            "{name} is not a registered bundled durable store; declare it in \
             durable_stores::DURABLE_STORES before backing it up"
        ));
    }
    if report.bundled_stores.contains_key(name) {
        return Err(format!("duplicate bundled durable store {name}"));
    }
    let rows = store.copy_into(&dst_dir.join(name))?;
    report.bundled_stores.insert(name.to_string(), rows);
    Ok(())
}

/// Copy every other store with original records that the engine has, but the files, through the
/// handle that has it open or from the closed file (MEDULLA-DURABLE-KERNEL-R862.17).
fn copy_registered_stores(
    data_dir: &std::path::Path,
    present: &BTreeSet<String>,
    files: bool,
    dst_dir: &std::path::Path,
    report: &mut BackupReport,
) -> Result<(), String> {
    for name in present {
        let held = report.bundled_stores.contains_key(name)
            || name == medulla_persistence_shardops::backup::ADMIN_MUTATIONS_FILE;
        if held || !durable_stores::is_bundled(name) || files != name.ends_with("blob.redb") {
            continue;
        }
        let (identity, layout) = durable_stores::bundled_store_authority(name)
            .ok_or_else(|| format!("this build can not open the store {name}"))?;
        let target = dst_dir.join(name);
        if let Some(parent) = target.parent() {
            std::fs::create_dir_all(parent).map_err(|error| error.to_string())?;
        }
        let counts = medulla_storage::backup_store_file(
            &data_dir.join(name),
            &medulla_storage::PhysicalStoreIdentity::new(identity)?,
            layout,
            &target,
        )
        .map_err(|error| format!("copy {name}: {error}"))?;
        report.bundled_stores.insert(name.clone(), counts.committed);
    }
    Ok(())
}

/// The state of every store of the bundle, the graph shards and the coordinator included.
fn states_of(
    present: &BTreeSet<String>,
    report: &BackupReport,
) -> Result<BTreeMap<String, StoreEntry>, String> {
    let mut contained = report.bundled_stores.clone();
    contained.insert(
        medulla_persistence_shardops::backup::ADMIN_MUTATIONS_FILE.to_string(),
        report.admin_mutations.committed,
    );
    for (index, counts) in report.shard_counts.iter().enumerate() {
        contained.insert(shard_filename(index), counts.committed);
    }
    durable_stores::store_states(present, &contained)
}

fn ensure_backup_stable(backend: &RedbBackend, before: &BackupBoundaries) -> Result<(), String> {
    let admin_after =
        medulla_storage::recovery_store_fingerprint(backend.admin_mutations.kernel())?;
    let xshard_after =
        medulla_persistence_shardops::backup::xshard_recovery_fingerprint(&before.shard0)?;
    if before.admin != admin_after || before.xshard != xshard_after {
        return Err(
            "recovery coordinator changed during backup; bundle remains unpublished".to_string(),
        );
    }
    Ok(())
}

impl RedbBackend {
    /// Start to delete stored files that nothing holds. Refused while a backup runs, which copies
    /// the files after the records that name them (MEDULLA-DURABLE-KERNEL-R862.17).
    pub fn start_file_deletion(
        &self,
    ) -> Result<medulla_persistence_shardops::move_or_backup::RunningDeletion, String> {
        self.move_or_backup.start_deletion()
    }

    /// Take an ONLINE consistent backup of the whole durable store into `dst_dir`
    /// (CONCEPT:MEDULLA-KG.sharding.reshard-on-restore), while the engine keeps serving. Per shard, opens an
    /// MVCC snapshot (CONCEPT:MEDULLA-KG.storage.snapshot-read-off-writer) on the LIVE writer's shared
    /// `Shard` and streams every table verbatim into a bundle shard file named by
    /// the MEDULLA-026 [`shard_filename`] scheme, then writes a `MANIFEST.json`
    /// ([`medulla_persistence_shardops::backup::BackupManifest`]). No quiesce: MVCC lets the snapshot read the
    /// shard's latest committed state concurrently with the writer, and commit-before-ack
    /// (CONCEPT:MEDULLA-KG.backend.authoritative-dispatch) makes each per-shard snapshot a self-consistent committed prefix.
    ///
    /// `engine_version` / `timestamp_secs` / `label` are CALLER-SUPPLIED — this library
    /// never reads the wall clock. `dst_dir` is created if absent and must not already
    /// hold bundle shard files (it refuses to overwrite).
    ///
    /// `extra_stores` carries the durable stores this backend does NOT own but that a
    /// restore is incomplete without — `rbac.redb` (identity/RBAC), `kv.redb` and
    /// the SQL catalog files of every tenant. redb
    /// takes an exclusive per-file lock, so this path cannot open them itself; the
    /// caller (which holds the live `ServerState`) hands in the live handles. The
    /// stores this backend DOES own (`node_info.redb`, `catalog.redb`) are added here.
    /// Every bundled store is declared in the manifest, as is every store deliberately
    /// left out — see [`super::super::durable_stores`].
    pub fn backup(
        &self,
        dst_dir: &std::path::Path,
        engine_version: &str,
        timestamp_secs: u64,
        label: &str,
        extra_stores: &[&dyn medulla_server_api::api::persistence::BundledStoreSource],
    ) -> Result<medulla_persistence_shardops::backup::BackupReport, String> {
        self.backup_checked(
            dst_dir,
            engine_version,
            timestamp_secs,
            label,
            extra_stores,
            None,
        )
        .map_err(String::from)
    }

    /// [`Self::backup`], whose refusal names the check that failed
    /// (MEDULLA-DURABLE-KERNEL-R862.11). `files_outside` is the place of the
    /// file content when it lies in an object store outside the engine.
    ///
    /// The files are copied last, after every record that can name one, and no file is deleted
    /// until they are copied. So the bundle holds the file of every reference it holds. A file
    /// that is stored during the copy can be in the bundle without a record that names it.
    pub fn backup_checked(
        &self,
        dst_dir: &std::path::Path,
        engine_version: &str,
        timestamp_secs: u64,
        label: &str,
        extra_stores: &[&dyn medulla_server_api::api::persistence::BundledStoreSource],
        files_outside: Option<&str>,
    ) -> Result<medulla_persistence_shardops::backup::BackupReport, Refusal> {
        let in_folder = RefusedCheck::BundleFolder.refusal();
        let _running = self
            .move_or_backup
            .start_backup()
            .map_err(RefusedCheck::MovingGraph.refusal())?;
        let bundle = OpenBundle::begin(dst_dir).map_err(&in_folder)?;
        let copied = self.copy_into_bundle(dst_dir, extra_stores, files_outside);
        let sealed = copied.and_then(|report| {
            bundle
                .seal(&report, engine_version, timestamp_secs, label)
                .map_err(&in_folder)?;
            Ok(report)
        });
        match sealed {
            Ok(report) => {
                tracing::info!(
                    "online backup complete: {} shards, {} graphs, {} non-shard durable store(s)",
                    report.shards,
                    report.graph_scopes(),
                    report.bundled_stores.len()
                );
                Ok(report)
            }
            Err(refusal) => {
                fail_bundle(dst_dir);
                Err(refusal)
            }
        }
    }

    /// Copy every store into the begun bundle and check it.
    fn copy_into_bundle(
        &self,
        dst_dir: &std::path::Path,
        extra_stores: &[&dyn medulla_server_api::api::persistence::BundledStoreSource],
        files_outside: Option<&str>,
    ) -> Result<medulla_persistence_shardops::backup::BackupReport, Refusal> {
        let of_transactions = RefusedCheck::OpenTransactions.refusal();
        let of_others = RefusedCheck::OtherStores.refusal();
        let data_dir = self
            .persist_dir()
            .ok_or_else(|| "the engine has no data directory".to_string())
            .map_err(&of_others)?;
        let bundles = dst_dir.parent().filter(|dir| *dir != data_dir);
        let list = || durable_stores::stores_present(&data_dir, bundles).map_err(&of_others);
        // An unknown store is refused before anything is copied.
        list()?;
        let boundaries_before = backup_boundaries(self).map_err(&of_transactions)?;
        let mut report = BackupReport {
            shards: self.shards.len(),
            ..Default::default()
        };
        #[cfg(feature = "security")]
        record_encryption_key(self, &mut report).map_err(RefusedCheck::DataKey.refusal())?;
        copy_shards(self, dst_dir, &mut report).map_err(RefusedCheck::GraphStores.refusal())?;
        copy_owned_stores(self, dst_dir, extra_stores, &mut report).map_err(&of_others)?;
        // Listed after the graph rows are copied: a store that began since then, such as the first
        // file of the engine, is copied when a row can name its content.
        let present = list()?;
        copy_registered_stores(&data_dir, &present, false, dst_dir, &mut report)
            .map_err(&of_others)?;
        ensure_backup_stable(self, &boundaries_before).map_err(&of_transactions)?;
        copy_registered_stores(&data_dir, &present, true, dst_dir, &mut report)
            .map_err(&of_others)?;
        report.stores = states_of(&present, &report).map_err(&of_others)?;
        if let Some(place) = files_outside {
            let entry =
                medulla_persistence_shardops::bundle_references::files_outside(dst_dir, place)
                    .map_err(&of_others)?;
            report
                .stores
                .insert(durable_stores::FILE_CONTENT.to_string(), entry);
        }
        let cipher = medulla_persistence_shardops::store_copy_upgrade::store_cipher()
            .map_err(RefusedCheck::DataKey.refusal())?;
        report.references = medulla_persistence_shardops::bundle_references::check_references(
            dst_dir,
            files_outside.is_some(),
            cipher.as_crypto(),
        )
        .map_err(RefusedCheck::References.refusal())?;
        Ok(report)
    }

    /// Group-commit batch-size / linger counters (CONCEPT:MEDULLA-KG.backend.adaptive-linger-coalesce). Returns shard 0's
    /// LIVE counter Arc (the only shard under K=1; observability callers are K=1). Use
    /// [`commit_stats_all`] for the per-shard view under K>1.
    pub fn commit_stats(&self) -> Arc<RedbCommitStats> {
        self.shard0().stats.clone()
    }

    /// Per-shard group-commit counters (CONCEPT:MEDULLA-KG.backend.sharded-k-way-durable observability).
    pub fn commit_stats_all(&self) -> Vec<Arc<RedbCommitStats>> {
        self.shards.iter().map(|s| s.stats.clone()).collect()
    }

    /// On-disk file path of each shard's redb database (CONCEPT:MEDULLA-KG.backend.sharded-k-way-durable diagnostics).
    pub fn shard_db_paths(&self) -> Vec<String> {
        self.shards.iter().map(|s| s.db_path.clone()).collect()
    }
}
