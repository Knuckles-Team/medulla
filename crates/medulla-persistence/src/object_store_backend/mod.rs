//! The object-store persistence backend, commit before ack
//! (MEDULLA-OBJECT-STORAGE-BACKEND-R003).
//!
//! [`ObjectStoreBackend`] is the object-store arm of the persistence layer:
//! the served commit chain (`PersistenceBackend::commit_mutation_batch`)
//! commits the batch to the local redb store first (step 1), then hands the
//! encoded, already-durable `BatchSegment` to [`ObjectPublisher::publish`]
//! for steps 2–4, and acks the caller only after the `HEAD` conditional put
//! (step 4, the fence) is confirmed by the store. A losing fence is
//! `OBJECT_PUBLISH_STALE`: the node discards its local commit. The next commit
//! of the graph publishes again if the root is still at the version of this
//! store, and is refused with the same code if another engine moved it.
//!
//! A held engine (`MEDULLA-DURABLE-KERNEL-R862.26`) neither reads nor writes the
//! root: the engine its store was copied from can still publish there.
//!
//! Open: a spec without a durability class refuses with
//! `OBJECT_DURABILITY_UNDECLARED`, the typed form of
//! [`medulla_storage_backend_spec::BackendSpecRefusal::MissingDurabilityClass`].

use std::sync::Arc;

#[cfg(feature = "redb")]
use medulla_direct_state::hold::EngineHold;
#[cfg(feature = "redb")]
use medulla_mutation_types::governance_record::RecordWrites;
#[cfg(feature = "redb")]
use medulla_storage_backend_spec::{BackendSpecRefusal, DurabilityClass, StorageBackendSpec};
#[cfg(feature = "redb")]
use medulla_storage_recovery::object::commit::{compare_root, RootComparison};
use medulla_storage_recovery::object::commit::{
    CommitRefusal, GraphBootstrap, ObjectPublisher, RootBase,
};
use medulla_storage_recovery::object::fetch::{
    CommitName, ObjectFetcher, ObjectHead, ObjectReadRefusal, VersionManifest,
};
#[cfg(feature = "redb")]
use medulla_types_contract::contract::ServerErrorCode;
#[cfg(feature = "redb")]
use medulla_types_contract::engine_hold_machine::EngineWork;
#[cfg(feature = "redb")]
use medulla_types_contract::object_root_machine::ObjectRootState;
use object_store::ObjectStore;

mod client;
pub use client::{
    process_env_secret, resolve_object_store_client, resolve_object_store_client_with, SecretLookup,
};
#[cfg(feature = "redb")]
mod shard_publisher;
#[cfg(feature = "redb")]
pub(crate) use shard_publisher::{attach_shard_publishers, ObjectRoot};

/// The tenant the served engine files its graph versions under in the root:
/// `<root>/engine/<graph>/`.
pub const OBJECT_ROOT_TENANT: &str = "engine";

/// The environment variable naming the archive destination: a
/// `StorageBackendSpec` JSON of the `object_store` variant carrying secret
/// references only (`MEDULLA-ENGINE-PARITY-R016.1`).
pub const ARCHIVE_BACKEND_ENV: &str = "MEDULLA_ARCHIVE_BACKEND";

/// Build the archive named by [`ARCHIVE_BACKEND_ENV`]: `Ok(None)` when the
/// variable is unset or empty (no archiver runs), `Ok(Some(_))` for a spec that
/// resolves through [`resolve_object_store_client`], and `Err("<wire_code>:
/// <detail>")` for a spec that does not parse or resolve.
pub fn archive_from_env(
) -> Result<Option<medulla_storage_recovery::object::archive::ObjectArchive>, String> {
    archive_from_setting(
        std::env::var(ARCHIVE_BACKEND_ENV).ok().as_deref(),
        &process_env_secret,
    )
}

/// [`archive_from_env`] over an explicit setting and secret lookup: the one function that
/// resolves the archive, so a caller that holds its configuration passes it in.
pub fn archive_from_setting(
    setting: Option<&str>,
    lookup: SecretLookup<'_>,
) -> Result<Option<medulla_storage_recovery::object::archive::ObjectArchive>, String> {
    let raw = match setting {
        Some(raw) if !raw.trim().is_empty() => raw,
        _ => return Ok(None),
    };
    let spec: StorageBackendSpec = serde_json::from_str(raw).map_err(|error| {
        format!("OBJECT_STORE_CLIENT_INVALID: {ARCHIVE_BACKEND_ENV} is not a backend spec: {error}")
    })?;
    let (store, root) = resolve_object_store_client_with(&spec, lookup)
        .map_err(|refusal| format!("{}: {refusal:?}", refusal.wire_code()))?;
    Ok(Some(
        medulla_storage_recovery::object::archive::ObjectArchive::new(store, root),
    ))
}

/// The environment variable naming the served durable backend: unset or
/// `local` is redb, otherwise a `StorageBackendSpec` JSON.
pub const STORAGE_BACKEND_ENV: &str = "MEDULLA_STORAGE_BACKEND";

/// Open the backend named by [`STORAGE_BACKEND_ENV`] at server startup
/// (MEDULLA-OBJECT-STORAGE-BACKEND-R002.1): `Ok(None)` for the redb default,
/// `Ok(Some(_))` for an `object_store` spec that is admitted, resolves to a
/// client through [`resolve_object_store_client`] and opens through
/// [`ObjectStoreBackend::open`], and `Err("<wire_code>: <detail>")` for a spec
/// that does not parse, admit or open. Every refusal precedes any effect.
pub fn open_from_env() -> Result<Option<ObjectStoreBackend>, String> {
    open_from_setting(
        std::env::var(STORAGE_BACKEND_ENV).ok().as_deref(),
        &process_env_secret,
    )
}

/// [`open_from_env`] over an explicit setting and secret lookup (see [`archive_from_setting`]).
pub fn open_from_setting(
    setting: Option<&str>,
    lookup: SecretLookup<'_>,
) -> Result<Option<ObjectStoreBackend>, String> {
    let spec = StorageBackendSpec::from_setting(setting)
        .map_err(|refusal| format!("STORAGE_BACKEND_UNKNOWN: {refusal:?}"))?;
    spec.admit().map_err(|refusal| match refusal.wire_code() {
        Some(code) => format!("{code}: {refusal:?}"),
        None => format!("storage_backend_refused: {refusal:?}"),
    })?;
    if matches!(spec, StorageBackendSpec::Local) {
        return Ok(None);
    }
    let (store, root) = resolve_object_store_client_with(&spec, lookup)
        .map_err(|refusal| format!("{}: {refusal:?}", refusal.wire_code()))?;
    ObjectStoreBackend::open(&spec, store, root)
        .map(Some)
        .map_err(|refusal| format!("{}: {refusal:?}", refusal.wire_code()))
}

/// Open the backend named by [`STORAGE_BACKEND_ENV`] and attach it to the local
/// store (MEDULLA-OBJECT-STORAGE-BACKEND-R002, R003): restore every graph the
/// root holds into `redb`, then make `redb` publish each commit to the root
/// before its ack. Returns the number of batches restored; `Ok(None)` for the
/// redb default. The restore client and the serving client are two clients,
/// because the restore runs on its own runtime. A held engine does not restore:
/// the root can hold what another engine wrote since, and its own content must
/// stay what the backup had (`MEDULLA-DURABLE-KERNEL-R862.26`).
#[cfg(feature = "redb")]
pub fn attach_from_env(
    redb: &mut crate::redb_backend::RedbBackend,
    hold: Arc<EngineHold>,
) -> Result<Option<usize>, String> {
    let Some(restoring) = open_from_env()? else {
        return Ok(None);
    };
    let restored = match hold.allows(EngineWork::ObjectRoot) {
        true => restoring.restore_blocking(redb, &hold)?,
        false => 0,
    };
    let publishing = open_from_env()?.ok_or_else(|| {
        format!("OBJECT_DURABILITY_UNDECLARED: {STORAGE_BACKEND_ENV} changed during startup")
    })?;
    redb.attach_object_store(Arc::new(publishing), hold)?;
    Ok(Some(restored))
}

/// Typed refusal at open. `wire_code` is the literal the wire boundary keeps
/// stable.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ObjectStoreOpenRefusal {
    /// The spec names no durability class.
    DurabilityUndeclared,
    /// The spec does not declare the `object_store` backend.
    WrongVariant,
    /// A secret reference names a variable that is unset or empty; the
    /// message names the field and never the value.
    SecretUnresolved {
        /// The spec field whose secret reference did not resolve.
        field: &'static str,
    },
    /// An `http` endpoint whose host is not loopback.
    PlainHttpNotLoopback,
    /// The object-store client could not be built from the resolved values.
    ClientBuild {
        /// Why the client builder refused.
        reason: String,
    },
    /// The spec itself refuses (an outside-database endpoint scheme).
    Spec(BackendSpecRefusal),
}

impl ObjectStoreOpenRefusal {
    /// The wire-stable refusal literal for this open refusal.
    pub fn wire_code(&self) -> &'static str {
        match self {
            Self::DurabilityUndeclared => "OBJECT_DURABILITY_UNDECLARED",
            Self::WrongVariant => "OBJECT_DURABILITY_UNDECLARED",
            Self::SecretUnresolved { .. } => "OBJECT_STORE_SECRET_UNRESOLVED",
            Self::PlainHttpNotLoopback => "OBJECT_STORE_PLAIN_HTTP_REFUSED",
            Self::ClientBuild { .. } => "OBJECT_STORE_CLIENT_INVALID",
            Self::Spec(refusal) => refusal.wire_code().unwrap_or("OBJECT_STORE_CLIENT_INVALID"),
        }
    }
}

/// The object-store arm of the persistence layer. The local redb store is a
/// cache the root overrides: at open, a local store behind `HEAD` replays the
/// missing batches, and a local store ahead of `HEAD` refuses the open with
/// `OBJECT_LOCAL_AHEAD` (nothing is purged silently).
#[derive(Debug, Clone)]
pub struct ObjectStoreBackend {
    publisher: ObjectPublisher,
    fetcher: ObjectFetcher,
    durability: DurabilityClass,
}

impl ObjectStoreBackend {
    /// Refuse an undeclared durability class before any effect
    /// (`OBJECT_DURABILITY_UNDECLARED`).
    pub fn open(
        spec: &StorageBackendSpec,
        store: Arc<dyn ObjectStore>,
        root: impl Into<String>,
    ) -> Result<Self, ObjectStoreOpenRefusal> {
        let durability = match spec {
            StorageBackendSpec::ObjectStore {
                durability: Some(durability),
                ..
            } => *durability,
            StorageBackendSpec::ObjectStore { .. } => {
                return Err(ObjectStoreOpenRefusal::DurabilityUndeclared);
            }
            StorageBackendSpec::Local => return Err(ObjectStoreOpenRefusal::WrongVariant),
        };
        let root = root.into();
        Ok(Self {
            publisher: ObjectPublisher::new(store.clone(), root.clone()),
            fetcher: ObjectFetcher::new(store, root),
            durability,
        })
    }

    /// The spec's durability class decides when a publish counts as durable.
    pub fn durability(&self) -> DurabilityClass {
        self.durability
    }

    /// Steps 2–4 of the commit-before-ack path over a commit that is final in
    /// the open local transaction. The commit chokepoint
    /// (`Shard::commit_batch`) calls this with the encoded `BatchSegment` of
    /// that commit; the returned `HEAD` carries the version the caller may ack
    /// only now (`ObjectStoreConditionalPut` means the store confirmed the
    /// conditional `HEAD` put). A [`CommitRefusal::PublishStale`] refusal fails
    /// the commit and the local transaction rolls back: the unacked write
    /// stays absent from both stores. `graph_version` is the graph version the
    /// commit leaves (`None` when it moves none). `root` is the graph as this
    /// store records it; a graph with no `HEAD` is bootstrapped from it first.
    pub async fn commit_mutation_batch(
        &self,
        tenant: &str,
        graph: &str,
        batch_segment: &[u8],
        graph_version: Option<u64>,
        root: &GraphBootstrap<'_>,
    ) -> Result<ObjectHead, CommitRefusal> {
        match self
            .publisher
            .publish(tenant, graph, batch_segment, graph_version, root)
            .await
        {
            Err(CommitRefusal::HeadMissing) => {
                self.publisher.bootstrap(tenant, graph, root).await?;
                // The new root starts at the version of this store, whatever a former one had.
                let root = GraphBootstrap {
                    left_behind_at: None,
                    ..root.clone()
                };
                self.publisher
                    .publish(tenant, graph, batch_segment, graph_version, &root)
                    .await
            }
            other => other,
        }
    }

    /// Publish one commit (steps 2-4) as the one-entry `BatchSegment` of this
    /// commit, and return only after the `HEAD` fence. The entry carries the
    /// caller's batch and its material, which the restore re-commits through
    /// the local store by the path the original took. A lost fence is
    /// `OBJECT_PUBLISH_STALE`; so is a root that another engine moved, for every
    /// commit of that graph until the node reopens from the root.
    /// `base` is what a root of the graph starts from, read only when one starts.
    /// `seal_key_id` is the id of the key that seals this store's values (`None`
    /// with at-rest encryption off); the root's first manifest records it.
    /// `left_behind_at` is the version of a root that this store went past while it
    /// was held; the commit begins that root anew.
    pub async fn publish_commit(
        &self,
        commit: &medulla_store::redb_store::commit_publish::PublishedCommit<'_>,
        base: &(dyn Fn() -> Result<RootBase, String> + Sync),
        seal_key_id: Option<String>,
        left_behind_at: Option<u64>,
    ) -> Result<ObjectHead, String> {
        let segment = rmp_serde::to_vec_named(&vec![commit.entry])
            .map_err(|error| format!("OBJECT_HEAD_MISSING: batch segment encode: {error}"))?;
        let base = || base().map_err(|detail| CommitRefusal::Remote { detail });
        let root = GraphBootstrap {
            graph_name: commit.catalog.name.clone(),
            graph_type: commit.catalog.graph_type,
            owner: commit.catalog.owner.clone(),
            incarnation_id: Some(commit.catalog.incarnation_id.clone()),
            event: commit.event,
            graph_version: commit.prior_graph_version,
            left_behind_at,
            seal_key_id,
            base: &base,
        };
        self.commit_mutation_batch(
            OBJECT_ROOT_TENANT,
            commit.graph_fname,
            &segment,
            commit.graph_version,
            &root,
        )
        .await
        .map_err(|refusal| match &refusal {
            CommitRefusal::Diverged { detail } => format!("{}: {detail}", refusal.wire_code()),
            _ => format!("{}: {refusal:?}", refusal.wire_code()),
        })
    }

    /// The head of every graph in the root with the last commit that it holds.
    #[cfg(feature = "redb")]
    pub async fn heads(&self) -> Result<Vec<RootHead>, String> {
        let read = |refusal: ObjectReadRefusal| format!("{}: {refusal:?}", refusal.wire_code());
        let graphs = self.fetcher.graphs(OBJECT_ROOT_TENANT).await;
        let mut heads = Vec::new();
        for graph in graphs.map_err(read)? {
            let head = match self.fetcher.head(OBJECT_ROOT_TENANT, &graph).await {
                Ok(head) => head,
                // A bootstrap that never finished: the directory holds no version.
                Err(ObjectReadRefusal::SegmentMissing { .. }) => continue,
                Err(refusal) => return Err(read(refusal)),
            };
            let manifest = self
                .fetcher
                .manifest(OBJECT_ROOT_TENANT, &graph, head.version)
                .await;
            let manifest = manifest.map_err(read)?;
            let last = match manifest.state {
                ObjectRootState::Live => self
                    .fetcher
                    .last_batch(OBJECT_ROOT_TENANT, &graph, &manifest)
                    .await
                    .map_err(read)?,
                ObjectRootState::Retired => Vec::new(),
            };
            heads.push(RootHead {
                last_commit: last_commit(&last)?.or_else(|| manifest.base_commit.clone()),
                manifest,
            });
        }
        Ok(heads)
    }

    /// Restore every graph the root holds into `redb` on a runtime of its own
    /// (the open path is synchronous), through [`Self::restore_into`]. It is the engine's own work.
    #[cfg(feature = "redb")]
    pub fn restore_blocking(
        &self,
        redb: &crate::redb_backend::RedbBackend,
        hold: &EngineHold,
    ) -> Result<usize, String> {
        let restore = || {
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .map_err(|error| format!("OBJECT_SEGMENT_MISSING: restore runtime: {error}"))?;
            runtime.block_on(self.restore_into(redb, hold))
        };
        std::thread::scope(|scope| {
            scope
                .spawn(|| {
                    medulla_semantic_index::unreadable::as_engine("object root restore", restore)
                })
                .join()
                .map_err(|_| "OBJECT_SEGMENT_MISSING: the restore thread panicked".to_string())?
        })
    }

    /// Restore the root into the local store: for each graph with a `HEAD`,
    /// read the head version (`ObjectFetcher::materialize` verifies every
    /// segment digest) and register the graph under the name, type, owner and
    /// incarnation its manifest records. A local graph of that name with another
    /// recorded owner refuses the restore (`CONFLICT`): its rows are never replaced
    /// by those of another tenant. A graph the root names as deleted is not
    /// registered, and a store that still holds that incarnation deletes it.
    ///
    /// A segment is either row pages (the version-zero snapshot of a bootstrapped
    /// graph, or a segment of a graph copy: [`medulla_storage_recovery::object::rows`]) or a
    /// list of commit entries. The row pages restore the graph's rows and install
    /// the graph version they stand for, which is the head's `graph_version` less
    /// the number of entries after them: every published entry is one commit and
    /// moves the version by exactly one. The entries then re-commit, in order,
    /// through the local store by the path each was first committed through, and
    /// an entry whose version the local graph already holds is skipped. The last one
    /// skipped, or else the commit the row pages stand for, must be a commit of this store:
    /// at the same version another engine can have committed something else, and then the
    /// graph refuses with `OBJECT_PUBLISH_STALE`. So does a graph with commits of its own
    /// below the row pages, which would replace them. A read never writes to the root. A
    /// graph whose local version ends past the head's
    /// refuses with `OBJECT_LOCAL_AHEAD`; one that ends before it refuses with
    /// `OBJECT_SEGMENT_MISSING`. Returns the number of entries applied.
    #[cfg(feature = "redb")]
    pub async fn restore_into(
        &self,
        redb: &crate::redb_backend::RedbBackend,
        hold: &EngineHold,
    ) -> Result<usize, String> {
        use medulla_server_api::api::persistence::PersistenceBackend;
        use medulla_storage_recovery::object::rows::{decode_row_pages, is_row_page_segment};
        use medulla_store::redb_store::commit_publish::BatchSegmentEntry;

        let read = |refusal: ObjectReadRefusal| format!("{}: {refusal:?}", refusal.wire_code());
        let local_version = |graph_fname: &str| -> Result<u64, String> {
            Ok(redb
                .graph_identity(graph_fname)?
                .map(|(_, _, local_version)| local_version)
                .unwrap_or(0))
        };
        let mut applied = 0;
        for graph_fname in self
            .fetcher
            .graphs(OBJECT_ROOT_TENANT)
            .await
            .map_err(read)?
        {
            let head = match self.fetcher.head(OBJECT_ROOT_TENANT, &graph_fname).await {
                Ok(head) => head,
                // A directory with no `HEAD` is a bootstrap that never finished: it holds no version.
                Err(ObjectReadRefusal::SegmentMissing { .. }) => continue,
                Err(refusal) => return Err(read(refusal)),
            };
            let manifest = self
                .fetcher
                .manifest(OBJECT_ROOT_TENANT, &graph_fname, head.version)
                .await
                .map_err(read)?;
            if left_behind(redb, hold, &manifest)? {
                continue;
            }
            let version = self
                .fetcher
                .materialize(OBJECT_ROOT_TENANT, &graph_fname, head.version)
                .await
                .map_err(read)?;
            // The root lists a graph by its path segment; the manifest names its real file name.
            let graph_fname = version.graph.clone();
            // Sealed values restore as stored, so the store must hold the key that
            // sealed them: refuse before anything is registered or written.
            if let Some(sealed_under) = version.seal_key_id.as_deref() {
                if redb.seal_key_id()?.as_deref() != Some(sealed_under) {
                    return Err(format!(
                        "OBJECT_SEAL_KEY_MISSING: refusing to restore graph {graph_fname} from the object root: its \
                         values are sealed under encryption key {sealed_under}, which this \
                         store does not hold; configure that key before restoring"
                    ));
                }
            }
            if version.state == ObjectRootState::Retired {
                // The graph was deleted under this incarnation. A store that still holds it
                // stopped before its own delete was final.
                if version.incarnation_id.is_some()
                    && redb.graph_incarnation(&graph_fname)? == version.incarnation_id
                {
                    redb.purge_graph(&graph_fname).await?;
                }
                continue;
            }
            redb.register_owned_graph(
                &graph_fname,
                &version.graph_name,
                version.graph_type,
                version.owner.clone(),
                version.incarnation_id.clone(),
            )
            .await?;

            let mut pages = decode_row_pages(&version.snapshot.bytes).map_err(|error| {
                format!(
                    "OBJECT_SEGMENT_MISSING: snapshot {}: {error}",
                    version.snapshot.key
                )
            })?;
            let mut entries: Vec<BatchSegmentEntry> = Vec::new();
            for segment in &version.batches {
                if segment.bytes.is_empty() {
                    continue;
                }
                if is_row_page_segment(&segment.bytes) {
                    pages.extend(decode_row_pages(&segment.bytes).map_err(|error| {
                        format!(
                            "OBJECT_SEGMENT_MISSING: row segment {}: {error}",
                            segment.key
                        )
                    })?);
                } else {
                    entries.extend(
                        rmp_serde::from_slice::<Vec<BatchSegmentEntry>>(&segment.bytes).map_err(
                            |error| {
                                format!(
                                    "OBJECT_SEGMENT_MISSING: batch segment {} does not decode: {error}",
                                    segment.key
                                )
                            },
                        )?,
                    );
                }
            }
            let base = version
                .graph_version
                .checked_sub(entries.len() as u64)
                .ok_or_else(|| {
                    format!(
                        "OBJECT_SEGMENT_MISSING: graph {graph_fname} is at version {} in the root, below its {} entries",
                        version.graph_version,
                        entries.len()
                    )
                })?;
            if base == 0 && !pages.is_empty() {
                return Err(format!(
                    "OBJECT_SEGMENT_MISSING: graph {graph_fname} holds row pages at graph version 0"
                ));
            }
            let mut local = local_version(&graph_fname)?;
            let not_ours = |at: u64| {
                format!(
                    "{}: {}. {MOVED_ADVICE}",
                    ServerErrorCode::ObjectPublishStale.as_str(),
                    not_in_this_store(&version.graph_name, at)
                )
            };
            let base_commit = match &version.base_commit {
                Some(commit) => Some(commit),
                None if base == 0 => None,
                None => {
                    return Err(format!(
                        "OBJECT_SEGMENT_MISSING: the root of graph {graph_fname} does not name the \
                         commit that its rows at version {base} stand for"
                    ))
                }
            };
            // The rows replace what the graph holds, so they only go into a graph without
            // commits. What a store below them has committed is not known to the root.
            if 0 < local && local < base {
                return Err(not_ours(base));
            }
            if let Some(commit) = base_commit.filter(|_| local < base) {
                let (mut nodes, mut edges, mut tables) = (Vec::new(), Vec::new(), Vec::new());
                for page in pages {
                    nodes.extend(page.nodes);
                    edges.extend(page.edges);
                    tables.extend(page.tables);
                }
                redb.restore_graph_rows(&graph_fname, nodes, edges, tables, (base, commit.clone()))
                    .await?;
                local = local_version(&graph_fname)?;
                if local != base {
                    return Err(format!(
                        "OBJECT_SEGMENT_MISSING: graph {graph_fname} restored to version {local}, the snapshot stands for {base}"
                    ));
                }
            }
            // Each store takes the commits of the root in their order, so the last one it
            // already has stands for those before it: an entry, or else the last commit before
            // the entries.
            let held = usize::try_from(local.saturating_sub(base)).unwrap_or(usize::MAX);
            let held = &entries[..entries.len().min(held)];
            let last = match held.last() {
                Some(entry) => Some(CommitName::of(&entry.record)),
                None => base_commit.cloned(),
            };
            if let Some(last) = last {
                let at = base + held.len() as u64;
                if !redb.holds_published_commit(&graph_fname, at, &last).await? {
                    return Err(not_ours(at));
                }
            }
            for (index, entry) in entries.iter().enumerate() {
                let target = base + index as u64 + 1;
                if local >= target {
                    continue;
                }
                // The entry was judged when it was first committed; its copy is applied as it is.
                medulla_kernel::kernel::dispatch_support::with_record_writes(
                    RecordWrites::AS_STORED,
                    self.replay_entry(redb, &graph_fname, entry),
                )
                .await?;
                local = local_version(&graph_fname)?;
                if local != target {
                    return Err(format!(
                        "OBJECT_SEGMENT_MISSING: replaying entry {} of graph {graph_fname} left it at version {local}, expected {target}",
                        index + 1
                    ));
                }
                applied += 1;
            }
            if local > version.graph_version {
                return Err(format!(
                    "{}: graph {graph_fname} is at version {local} locally and at {} in the root; the local copy is ahead and is not purged",
                    medulla_types_contract::contract::ServerErrorCode::ObjectLocalAhead.as_str(),
                    version.graph_version
                ));
            }
            if local < version.graph_version {
                return Err(format!(
                    "OBJECT_SEGMENT_MISSING: graph {graph_fname} restored to version {local}, the root head is at {}",
                    version.graph_version
                ));
            }
        }
        Ok(applied)
    }

    /// Re-commit one published entry through the local store by the path its
    /// material names.
    #[cfg(feature = "redb")]
    async fn replay_entry(
        &self,
        redb: &crate::redb_backend::RedbBackend,
        graph_fname: &str,
        entry: &medulla_store::redb_store::commit_publish::BatchSegmentEntry,
    ) -> Result<(), String> {
        use medulla_server_api::api::persistence::{
            CrossModalCommitArgs, PersistenceBackend, StagedStateCommit,
        };
        use medulla_store::redb_store::commit_publish::CommitMaterial;

        let mut record = entry.record.clone();
        record.batch.mark_record_writes(RecordWrites::AS_STORED);
        match &entry.material {
            CommitMaterial::Compact => {
                redb.commit_mutation_batch(
                    graph_fname,
                    &record.batch,
                    record.result_msgpack.as_deref(),
                    record.committed_at_ms,
                )
                .await?;
            }
            CommitMaterial::Staged {
                authoritative_state_msgpack,
                audited,
                origin_method,
            } => {
                redb.commit_mutation_batch_state(StagedStateCommit {
                    graph_fname,
                    batch: &record.batch,
                    authoritative_state_msgpack: authoritative_state_msgpack.clone(),
                    result_msgpack: record.result_msgpack.as_deref(),
                    committed_at_ms: record.committed_at_ms,
                    audited: *audited,
                    origin_method: medulla_kernel::same_as_guard::stored_approval_origin(
                        origin_method.as_deref(),
                    ),
                })
                .await?;
            }
            CommitMaterial::Segmented => {
                // Unreachable: the commit path refuses a segmented commit on a publishing
                // shard before any write (RDF_BULK_COMMIT_BACKEND_UNSUPPORTED), so no such
                // material is ever published. Kept as a guard, never as a recovery path.
                return Err(
                    "RDF_BULK_COMMIT_BACKEND_UNSUPPORTED: segmented commits are never published"
                        .to_string(),
                );
            }
            CommitMaterial::CrossModal {
                methods,
                vectors,
                blob_refs,
                measurements,
            } => {
                redb.commit_mutation_batch_crossmodal(CrossModalCommitArgs {
                    graph_fname,
                    batch: &record.batch,
                    methods,
                    vectors,
                    blob_refs,
                    measurements,
                    result_msgpack: record.result_msgpack.as_deref(),
                    committed_at_ms: record.committed_at_ms,
                })
                .await?;
            }
            CommitMaterial::ChangeEnvelope {
                envelope,
                source_budget,
            } => {
                match source_budget {
                    Some(authority) => {
                        redb.commit_repository_change_envelope(
                            graph_fname,
                            envelope,
                            authority.clone(),
                            record.committed_at_ms,
                        )
                        .await
                    }
                    None => {
                        redb.commit_change_envelope(graph_fname, envelope, record.committed_at_ms)
                            .await
                    }
                }?;
            }
            CommitMaterial::TopUp { transition_msgpack } => {
                #[cfg(feature = "raft")]
                {
                    let transition = rmp_serde::from_slice(transition_msgpack).map_err(|error| {
                        format!("OBJECT_SEGMENT_MISSING: top-up transition does not decode: {error}")
                    })?;
                    redb.commit_repository_enrichment_top_up(
                        graph_fname,
                        transition,
                        record.committed_at_ms,
                    )
                    .await?;
                }
                #[cfg(not(feature = "raft"))]
                {
                    let _ = transition_msgpack;
                    return Err(
                        "OBJECT_SEGMENT_MISSING: the root holds a top-up entry and this build has no raft feature"
                            .to_string(),
                    );
                }
            }
            CommitMaterial::Drain { methods } => {
                redb.replay_drain(graph_fname, &record.batch.batch_id, methods.clone())
                    .await?;
            }
            CommitMaterial::VersionBump => {
                redb.replay_version_bump(graph_fname, &record.batch.batch_id)
                    .await?;
            }
        }
        Ok(())
    }
}

/// Whether the root `head` stays behind this store, which wrote bookkeeping past it while it was
/// held (`MEDULLA-DURABLE-KERNEL-R862.26`). The next commit of the graph begins the root anew. If
/// that happened already and its last step is missing, the root is read like any other.
#[cfg(feature = "redb")]
fn left_behind(
    redb: &crate::redb_backend::RedbBackend,
    hold: &EngineHold,
    head: &VersionManifest,
) -> Result<bool, String> {
    let Some(at) = hold.root_version(&head.graph) else {
        return Ok(false);
    };
    let incarnation = redb.graph_incarnation(&head.graph)?;
    match compare_root(head, incarnation.as_deref(), at) {
        RootComparison::Same => Ok(true),
        RootComparison::Moved(_) if began_here(head, incarnation.as_deref(), at) => {
            hold.forget_root_version(&head.graph)?;
            Ok(false)
        }
        RootComparison::OfAnEarlierGraph => Ok(true),
        RootComparison::Moved(detail) => Err(format!(
            "{}: {detail}. {MOVED_ADVICE}",
            ServerErrorCode::ObjectPublishStale.as_str()
        )),
    }
}

/// What is wrong when another engine committed the version `at` of the root.
#[cfg(feature = "redb")]
fn not_in_this_store(graph: &str, at: u64) -> String {
    format!(
        "graph {graph} has a commit in the object root, at version {at}, that is not in this store"
    )
}

/// Whether the root was begun after the version `at`. Only a store that went past it does that:
/// every other engine goes on with the root it has.
#[cfg(feature = "redb")]
fn began_here(head: &VersionManifest, incarnation: Option<&str>, at: u64) -> bool {
    head.state == ObjectRootState::Live
        && head.incarnation_id.as_deref() == incarnation
        && head.began_at() > at
}

/// What a person can do when the root is not where this store left it.
#[cfg(feature = "redb")]
const MOVED_ADVICE: &str =
    "The engine that this store was copied from still runs or ran on. Start \
    with an empty data directory to take the content of the object root, or configure another \
    object root to keep the content of this store";

/// The head of a graph in the root.
#[cfg(feature = "redb")]
pub struct RootHead {
    pub(crate) manifest: VersionManifest,
    /// The last commit in the root; none in a retired root or one at version zero.
    last_commit: Option<CommitName>,
}

/// The last commit in the bytes of a batch segment.
#[cfg(feature = "redb")]
fn last_commit(segment: &[u8]) -> Result<Option<CommitName>, String> {
    use medulla_storage_recovery::object::rows::is_row_page_segment;
    use medulla_store::redb_store::commit_publish::BatchSegmentEntry;
    if segment.is_empty() || is_row_page_segment(segment) {
        return Ok(None);
    }
    let mut entries: Vec<BatchSegmentEntry> = rmp_serde::from_slice(segment).map_err(|error| {
        format!("OBJECT_SEGMENT_MISSING: the last batch does not decode: {error}")
    })?;
    Ok(entries.pop().map(|entry| CommitName::of(&entry.record)))
}

/// What the object root has that this store does not (`MEDULLA-DURABLE-KERNEL-R862.26`).
#[cfg(feature = "redb")]
#[derive(Default)]
pub(crate) struct RootDifference {
    /// One sentence for each graph; empty when the engine can take the root over.
    pub(crate) moved: Vec<String>,
    /// The version of the root of each graph that this store has all of and is past.
    pub(crate) behind: std::collections::BTreeMap<String, u64>,
}

/// Compare the root with this store. The store has all of a graph's root when its own record of
/// finished requests holds the last commit of the root. The graph version alone does not tell: a
/// restore and a move between shard files count one more, as one commit of the other engine does.
#[cfg(feature = "redb")]
pub(crate) async fn compare_with_root(
    redb: &crate::redb_backend::RedbBackend,
    hold: &EngineHold,
    heads: &[RootHead],
) -> Result<RootDifference, String> {
    let mut found = RootDifference::default();
    for RootHead {
        manifest: head,
        last_commit,
    } in heads
    {
        let name = &head.graph_name;
        let Some((_, _, local)) = redb.graph_identity(&head.graph)? else {
            if head.state == ObjectRootState::Live {
                found
                    .moved
                    .push(format!("graph {name} is only in the object root"));
            }
            continue;
        };
        let here = match last_commit {
            Some(last) => Some(
                redb.holds_published_commit(&head.graph, head.graph_version, last)
                    .await?,
            ),
            None => None,
        };
        let at = match here {
            Some(_) => head.graph_version,
            None => hold.root_version(&head.graph).unwrap_or(local),
        };
        let incarnation = redb.graph_incarnation(&head.graph)?;
        match compare_root(head, incarnation.as_deref(), at) {
            RootComparison::Moved(detail) => found.moved.push(detail),
            RootComparison::OfAnEarlierGraph => {}
            RootComparison::Same if here == Some(false) => {
                found
                    .moved
                    .push(not_in_this_store(name, head.graph_version));
            }
            RootComparison::Same if local != head.graph_version => {
                found.behind.insert(head.graph.clone(), head.graph_version);
            }
            RootComparison::Same => {}
        }
    }
    Ok(found)
}

#[cfg(test)]
mod tests;
