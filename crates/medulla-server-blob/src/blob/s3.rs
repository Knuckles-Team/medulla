//! S3 / MinIO content-addressed chunk backend (CONCEPT:MEDULLA-KG.storage.blob-namespace) — feature `blob-s3`.
//!
//! The fleet/billions-scale answer behind the SAME [`ChunkStore`] trait: chunk
//! bytes go to an object store (native multipart, lifecycle, replication, erasure
//! coding, virtually unbounded), and a small redb sidecar keeps ONLY the manifests,
//! refcounts, and a chunk-presence index. The protocol frames, cursors, manifest
//! shape and graph linkage are byte-identical to the native redb backend; only the
//! body of the chunk methods changes.
//!
//! This pulls the `object_store` SDK, so it lives behind a SEPARATE `blob-s3`
//! feature (NOT folded into `blob`/`node`/`cluster`/`full`/`pi`): the Pi/default
//! build links no object-store SDK. The `blob` feature alone gives the native
//! redb-CAS; `blob-s3` is an explicit opt-in for object-store deployments.
//!
//! Configuration (read at open): `MEDULLA_BLOB_S3_BUCKET` (required),
//! `MEDULLA_BLOB_S3_PREFIX` (default `cas/chunks`). Endpoint/credentials
//! come from the standard AWS env (`AWS_ENDPOINT`, `AWS_REGION`, `AWS_ACCESS_KEY_ID`,
//! `AWS_SECRET_ACCESS_KEY`) — set `AWS_ENDPOINT` to a MinIO URL for MinIO.

use object_store::aws::AmazonS3Builder;
use object_store::path::Path as ObjPath;
use object_store::{ObjectStore, ObjectStoreExt};

use super::store::{
    BlobManifest, ChunkStore, HolderChange, HolderOutcome, HolderReconcile, ReconcileStats,
    RedbChunkStore, SweepRequest, SweepStats,
};
use medulla_protocol_types::mutation_batch::MutationBatch;
use std::collections::BTreeSet;
use std::sync::Arc;

/// The longest wait for one call. A call makes at most two requests, and the client gives
/// each up after 180 s of retries and a last attempt of 30 s, so its own error comes first.
const OBJECT_CALL_LIMIT: std::time::Duration = std::time::Duration::from_secs(480);

/// The runtime that drives the object-store client for the sync [`ChunkStore`] methods.
///
/// A served call may reach the store from any thread, a runtime worker included (a wire
/// listener's connection task, for one). There a nested `block_on` panics, and so does
/// dropping a runtime that joins its workers. So a call runs as a task on this runtime
/// while its caller waits on a channel, and the runtime is shut down without joining.
struct ObjectRuntime(Option<tokio::runtime::Runtime>);

impl ObjectRuntime {
    fn start() -> Result<Self, String> {
        tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .thread_name("medulla-blob-s3")
            .enable_all()
            .build()
            .map(|runtime| Self(Some(runtime)))
            .map_err(|e| e.to_string())
    }

    /// Run `call` on this runtime and wait for its answer from any thread.
    fn wait<T: Send + 'static>(
        &self,
        call: impl std::future::Future<Output = Result<T, String>> + Send + 'static,
    ) -> Result<T, String> {
        let runtime = self
            .0
            .as_ref()
            .ok_or("the object-store runtime has stopped")?;
        let (answer, answered) = std::sync::mpsc::sync_channel(1);
        runtime.spawn(async move {
            // The receiver is gone only when the caller stopped waiting.
            let _ = answer.send(call.await);
        });
        answered
            .recv_timeout(OBJECT_CALL_LIMIT)
            .map_err(|_| "the object-store call ended without an answer".to_string())?
    }
}

impl Drop for ObjectRuntime {
    fn drop(&mut self) {
        if let Some(runtime) = self.0.take() {
            runtime.shutdown_background();
        }
    }
}

/// Object-store-backed CAS. Chunk bytes live in S3/MinIO keyed by their digest;
/// the manifests + refcounts live in a local redb sidecar (reusing
/// [`RedbChunkStore`] for everything except the chunk bytes).
pub struct S3ChunkStore {
    store: Arc<dyn ObjectStore>,
    prefix: String,
    /// Sidecar: manifests + refcounts (and the dedup presence check is an S3 HEAD).
    sidecar: RedbChunkStore,
    rt: ObjectRuntime,
}

impl S3ChunkStore {
    /// Open the object-store CAS. `persist_dir` holds the redb sidecar (manifests +
    /// refcounts); the chunk bytes go to the configured bucket.
    pub fn open(persist_dir: &str) -> Result<Self, String> {
        Self::open_from(persist_dir, &|name| std::env::var(name).ok())
    }

    /// [`Self::open`] over an injected setting lookup. A build with `blob-s3` serves chunks
    /// from the bucket only: with no bucket configured it refuses to open, before any
    /// sidecar file is created, and never falls back to the local CAS.
    pub fn open_from(
        persist_dir: &str,
        lookup: &dyn Fn(&str) -> Option<String>,
    ) -> Result<Self, String> {
        Self::open_with(persist_dir, lookup, AmazonS3Builder::from_env())
    }

    /// [`Self::open_from`] over a given object-store client builder: the endpoint and
    /// credentials come from `client`, the bucket and prefix from `lookup`.
    fn open_with(
        persist_dir: &str,
        lookup: &dyn Fn(&str) -> Option<String>,
        client: AmazonS3Builder,
    ) -> Result<Self, String> {
        let bucket = lookup("MEDULLA_BLOB_S3_BUCKET")
            .ok_or("MEDULLA_BLOB_S3_BUCKET is required for the blob-s3 backend")?;
        let prefix = lookup("MEDULLA_BLOB_S3_PREFIX").unwrap_or_else(|| "cas/chunks".into());
        // The object-store HTTP client is built without a bundled crypto provider, so the process
        // must have one before the first client is built (the ring provider the server's TLS
        // uses). Another installer winning the race is fine: any installed provider serves.
        let _ = rustls::crypto::ring::default_provider().install_default();
        let store = client
            .with_bucket_name(bucket)
            .build()
            .map_err(|e| e.to_string())?;
        Ok(Self {
            store: Arc::new(store),
            prefix,
            sidecar: RedbChunkStore::open_external_chunk_sidecar(persist_dir)?,
            rt: ObjectRuntime::start()?,
        })
    }

    fn chunk_path(&self, digest: &str) -> ObjPath {
        // Sharded prefix keeps the object listing tractable: cas/chunks/ab/cd/<digest>.
        let (a, b) = (&digest[0..2], &digest[2..4]);
        ObjPath::from(format!("{}/{}/{}/{}", self.prefix, a, b, digest))
    }

    /// Delete the chunk objects a sidecar sweep plan reclaims; an object that is
    /// already gone counts as deleted. Returns how many were planned.
    fn delete_chunk_objects(&self, digests: &BTreeSet<String>) -> Result<u64, String> {
        for digest in digests {
            let path = self.chunk_path(digest);
            let store = Arc::clone(&self.store);
            self.rt.wait(async move {
                match store.delete(&path).await {
                    Ok(_) | Err(object_store::Error::NotFound { .. }) => Ok(()),
                    Err(error) => Err(error.to_string()),
                }
            })?;
        }
        Ok(digests.len() as u64)
    }
}

impl ChunkStore for S3ChunkStore {
    fn put_chunk(&self, bytes: &[u8]) -> Result<(String, bool), String> {
        if bytes.len() > super::store::MAX_BLOB_CHUNK_BYTES {
            return Err("blob chunk exceeds resource limits".to_string());
        }
        let digest = super::store::hex_digest(bytes);
        let path = self.chunk_path(&digest);
        let store = Arc::clone(&self.store);
        let payload = object_store::PutPayload::from(bytes.to_vec());
        self.rt.wait(async move {
            // Dedup: a HEAD on the content-addressed key. Present ⇒ skip the PUT.
            match store.head(&path).await {
                Ok(_) => Ok((digest, false)),
                Err(object_store::Error::NotFound { .. }) => {
                    store.put(&path, payload).await.map_err(|e| e.to_string())?;
                    Ok((digest, true))
                }
                Err(e) => Err(e.to_string()),
            }
        })
    }

    fn get_chunk(&self, digest: &str) -> Result<Option<Vec<u8>>, String> {
        super::store::validate_digest(digest)?;
        let path = self.chunk_path(digest);
        let store = Arc::clone(&self.store);
        self.rt.wait(async move {
            match store.head(&path).await {
                Ok(meta) if meta.size > super::store::MAX_BLOB_CHUNK_BYTES as u64 => {
                    return Err("stored blob chunk exceeds resource limits".to_string());
                }
                Ok(_) => {}
                Err(object_store::Error::NotFound { .. }) => return Ok(None),
                Err(error) => return Err(error.to_string()),
            }
            match store.get(&path).await {
                Ok(r) => {
                    let bytes = r.bytes().await.map_err(|e| e.to_string())?;
                    if bytes.len() > super::store::MAX_BLOB_CHUNK_BYTES {
                        return Err("stored blob chunk exceeds resource limits".to_string());
                    }
                    Ok(Some(bytes.to_vec()))
                }
                Err(object_store::Error::NotFound { .. }) => Ok(None),
                Err(e) => Err(e.to_string()),
            }
        })
    }

    // Manifests + refcounts + GC bookkeeping live in the redb sidecar.
    fn put_manifest(&self, blob_digest: &str, manifest: &BlobManifest) -> Result<(), String> {
        self.sidecar.put_manifest(blob_digest, manifest)
    }

    fn get_manifest(&self, blob_digest: &str) -> Result<Option<BlobManifest>, String> {
        self.sidecar.get_manifest(blob_digest)
    }

    fn incref(&self, blob_digest: &str) -> Result<u64, String> {
        self.sidecar.incref(blob_digest)
    }

    fn decref(&self, blob_digest: &str) -> Result<u64, String> {
        self.sidecar.decref(blob_digest)
    }

    fn refcount(&self, blob_digest: &str) -> Result<u64, String> {
        self.sidecar.refcount(blob_digest)
    }

    fn sweep(&self) -> Result<SweepStats, String> {
        // Delete the objects the sidecar plan reclaims BEFORE the sidecar sweep
        // drops the manifests that name them. The sidecar sweep decides again at
        // its own (later) instant, so it can only reclaim more rows, which leaves
        // an unreferenced object behind rather than a manifest without its bytes.
        let request = SweepRequest::default();
        let now = medulla_kernel::kernel::dispatch_support::authoritative_now_ms();
        let deleted =
            self.delete_chunk_objects(&self.sidecar.sweep_preview_chunks(&request, now)?)?;
        let mut stats = self.sidecar.sweep()?;
        stats.chunks_reclaimed = deleted;
        Ok(stats)
    }

    fn chunk_count(&self) -> Result<u64, String> {
        // Object count is an O(N) S3 list; report the sidecar's manifest-derived
        // distinct-chunk estimate instead, which is what observability needs.
        self.sidecar.distinct_referenced_chunks()
    }

    fn blob_count(&self) -> Result<u64, String> {
        self.sidecar.blob_count()
    }

    fn mutation_version(&self, tenant: &str, graph: &str) -> Result<u64, String> {
        self.sidecar.mutation_version(tenant, graph)
    }

    fn sweep_batch(
        &self,
        request: &SweepRequest,
        batch: &MutationBatch,
        committed_at_ms: u64,
    ) -> Result<SweepStats, String> {
        let planned = self
            .sidecar
            .sweep_preview_chunks(request, committed_at_ms)?;
        let deleted = self.delete_chunk_objects(&planned)?;
        self.sidecar
            .sweep_batch_with_external_chunks(request, batch, committed_at_ms, deleted)
    }

    fn begin_upload_batch(
        &self,
        cursor: u64,
        chunk_size: u32,
        owner_scope: &str,
        batch: &MutationBatch,
        committed_at_ms: u64,
    ) -> Result<u64, String> {
        self.sidecar
            .begin_upload_batch(cursor, chunk_size, owner_scope, batch, committed_at_ms)
    }

    fn put_upload_chunk_batch(
        &self,
        cursor: u64,
        bytes: &[u8],
        batch: &MutationBatch,
        committed_at_ms: u64,
    ) -> Result<(String, u32), String> {
        // The local sidecar retains the authoritative chunk until the batch and
        // durable upload cursor commit. S3 is an idempotent content-addressed
        // projection, so a crash can only leave an extra recoverable object.
        let _ = self.put_chunk(bytes)?;
        self.sidecar
            .put_upload_chunk_batch(cursor, bytes, batch, committed_at_ms)
    }

    fn load_upload(&self, cursor: u64) -> Result<Option<BlobManifest>, String> {
        self.sidecar.load_upload(cursor)
    }

    fn commit_upload_batch(
        &self,
        cursor: u64,
        batch: &MutationBatch,
        committed_at_ms: u64,
    ) -> Result<String, String> {
        self.sidecar
            .commit_upload_batch(cursor, batch, committed_at_ms)
    }

    fn upload_cursor_high_water(&self) -> Result<u64, String> {
        self.sidecar.upload_cursor_high_water()
    }

    fn holder_batch(
        &self,
        change: &HolderChange,
        batch: &MutationBatch,
        committed_at_ms: u64,
    ) -> Result<HolderOutcome, String> {
        self.sidecar.holder_batch(change, batch, committed_at_ms)
    }

    fn reconcile_holders_batch(
        &self,
        request: &HolderReconcile,
        batch: &MutationBatch,
        committed_at_ms: u64,
    ) -> Result<ReconcileStats, String> {
        self.sidecar
            .reconcile_holders_batch(request, batch, committed_at_ms)
    }
}

#[cfg(test)]
mod tests {
    use super::S3ChunkStore;

    // spec: MEDULLA-CONTRACT-R080.1
    /// A `blob-s3` build with no bucket configured fails closed: the open is refused with
    /// the setting it needs, and no sidecar is created in the persist directory.
    #[test]
    fn a_blob_s3_store_without_a_bucket_refuses_to_open() {
        let dir = tempfile::tempdir().expect("temp dir");
        let persist = dir.path().to_str().expect("utf-8 temp path");
        let refused = match S3ChunkStore::open_from(persist, &|_| None) {
            Ok(_) => panic!("a blob-s3 store without a bucket must not open"),
            Err(error) => error,
        };
        assert!(refused.contains("MEDULLA_BLOB_S3_BUCKET"), "{refused}");
        let created: Vec<_> = std::fs::read_dir(dir.path())
            .expect("read persist dir")
            .collect();
        assert!(created.is_empty(), "nothing is created: {created:?}");
    }

    /// A served call may run on a runtime worker (a wire listener's connection task): every
    /// object call answers there, and the store is dropped there without a panic.
    // spec: MEDULLA-CONTRACT-R080.1
    #[tokio::test]
    async fn object_calls_answer_on_a_runtime_worker() {
        use super::{ChunkStore, ObjectRuntime, RedbChunkStore};
        let dir = tempfile::tempdir().expect("temp dir");
        let persist = dir.path().to_str().expect("utf-8 temp path");
        let store = S3ChunkStore {
            store: std::sync::Arc::new(object_store::memory::InMemory::new()),
            prefix: "cas/chunks".into(),
            sidecar: RedbChunkStore::open_external_chunk_sidecar(persist).expect("sidecar"),
            rt: ObjectRuntime::start().expect("runtime"),
        };
        let bytes = b"a chunk stored from a runtime worker";
        let (digest, written) = store.put_chunk(bytes).expect("put");
        assert!(written, "a new chunk is written");
        assert!(
            !store.put_chunk(bytes).expect("put again").1,
            "deduplicated"
        );
        assert_eq!(store.get_chunk(&digest).expect("get"), Some(bytes.to_vec()));
        store
            .delete_chunk_objects(&std::collections::BTreeSet::from([digest.clone()]))
            .expect("delete");
        assert_eq!(store.get_chunk(&digest).expect("read after delete"), None);
        drop(store);
    }

    /// One live round trip against an S3-compatible object store: a chunk is put, read
    /// back, listed under its prefix, deleted, and is gone on the read after the delete.
    /// The endpoint, credentials and an existing bucket come from `MEDULLA_TEST_S3_*`
    /// settings the CI leg provides with a disposable store; the test fails without them.
    // spec: MEDULLA-CONTRACT-R080.2
    #[cfg(feature = "live-object-store")]
    #[test]
    fn a_chunk_round_trips_through_a_live_object_store() {
        use super::ChunkStore;
        use object_store::aws::AmazonS3Builder;
        use object_store::path::Path as ObjPath;
        use object_store::ObjectStore;

        let setting = |name: &str| {
            std::env::var(name).unwrap_or_else(|_| panic!("the live leg provides {name}"))
        };
        let bucket = setting("MEDULLA_TEST_S3_BUCKET");
        let client = AmazonS3Builder::new()
            .with_endpoint(setting("MEDULLA_TEST_S3_ENDPOINT"))
            .with_access_key_id(setting("MEDULLA_TEST_S3_ACCESS_KEY"))
            .with_secret_access_key(setting("MEDULLA_TEST_S3_SECRET_KEY"))
            .with_region("us-east-1")
            .with_allow_http(true)
            .with_virtual_hosted_style_request(false);
        let dir = tempfile::tempdir().expect("temp dir");
        let persist = dir.path().to_str().expect("utf-8 temp path");
        let lookup = |name: &str| match name {
            "MEDULLA_BLOB_S3_BUCKET" => Some(bucket.clone()),
            "MEDULLA_BLOB_S3_PREFIX" => Some("round-trip".to_string()),
            _ => None,
        };
        let store = S3ChunkStore::open_with(persist, &lookup, client).expect("store opens");

        let bytes = b"a chunk that travels to the object store and back".to_vec();
        let (digest, written) = store.put_chunk(&bytes).expect("put");
        assert!(written, "a new chunk is written");
        assert_eq!(store.get_chunk(&digest).expect("get"), Some(bytes.clone()));

        let path = store.chunk_path(&digest);
        let parent = ObjPath::from(format!("round-trip/{}/{}", &digest[0..2], &digest[2..4]));
        let objects = std::sync::Arc::clone(&store.store);
        let listed = store
            .rt
            .wait(async move {
                objects
                    .list_with_delimiter(Some(&parent))
                    .await
                    .map_err(|e| e.to_string())
            })
            .expect("list");
        assert!(
            listed.objects.iter().any(|object| object.location == path),
            "the chunk is listed under its prefix: {:?}",
            listed.objects
        );

        store
            .delete_chunk_objects(&std::collections::BTreeSet::from([digest.clone()]))
            .expect("delete");
        assert_eq!(store.get_chunk(&digest).expect("read after delete"), None);
    }
}
