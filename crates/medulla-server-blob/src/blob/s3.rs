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
//! `AWS_SECRET_ACCESS_KEY`) — set `AWS_ENDPOINT` to a MinIO URL for MinIO. The
//! client's HTTP stack runs on the explicit outbound TLS configuration, trusting the
//! operator CA file (`tls.operator_ca_file`) when one is configured
//! (MEDULLA-DURABLE-KERNEL-R881.3).

use std::path::Path;

use object_store::path::Path as ObjPath;
use object_store::{ObjectStore, ObjectStoreExt};
use tokio::runtime::Runtime;

use super::store::{
    BlobManifest, ChunkStore, HolderChange, HolderOutcome, HolderReconcile, ReconcileStats,
    RedbChunkStore, SweepRequest, SweepStats,
};
use medulla_protocol_types::mutation_batch::MutationBatch;
use std::collections::BTreeSet;

/// Object-store-backed CAS. Chunk bytes live in S3/MinIO keyed by their digest;
/// the manifests + refcounts live in a local redb sidecar (reusing
/// [`RedbChunkStore`] for everything except the chunk bytes).
pub struct S3ChunkStore {
    store: Box<dyn ObjectStore>,
    prefix: String,
    /// Sidecar: manifests + refcounts (and the dedup presence check is an S3 HEAD).
    sidecar: RedbChunkStore,
    /// A dedicated current-thread runtime to drive the async object_store calls
    /// from this sync trait without requiring an ambient tokio runtime.
    rt: Runtime,
}

/// The chunk store's S3 client for `bucket`, built from the standard AWS environment on
/// the explicit outbound TLS configuration that trusts `operator_ca` beside the bundled
/// roots. A bad operator CA file refuses with its named outbound TLS error.
pub fn s3_chunk_client(
    bucket: String,
    operator_ca: Option<&Path>,
) -> Result<Box<dyn ObjectStore>, String> {
    let store = medulla_federation::outbound_tls::s3_builder_from_env(operator_ca)
        .map_err(|error| error.to_string())?
        .with_bucket_name(bucket)
        .build()
        .map_err(|e| e.to_string())?;
    Ok(Box::new(store))
}

impl S3ChunkStore {
    /// Open the object-store CAS. `persist_dir` holds the redb sidecar (manifests +
    /// refcounts); the chunk bytes go to the configured bucket.
    pub fn open(persist_dir: &str) -> Result<Self, String> {
        let bucket = std::env::var("MEDULLA_BLOB_S3_BUCKET")
            .map_err(|_| "MEDULLA_BLOB_S3_BUCKET is required for the blob-s3 backend")?;
        let prefix =
            std::env::var("MEDULLA_BLOB_S3_PREFIX").unwrap_or_else(|_| "cas/chunks".into());
        let store = s3_chunk_client(
            bucket,
            medulla_server_api::knob_config::tls_operator_ca_file(),
        )?;
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|e| e.to_string())?;
        Ok(Self {
            store,
            prefix,
            sidecar: RedbChunkStore::open_external_chunk_sidecar(persist_dir)?,
            rt,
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
            self.rt.block_on(async {
                match self.store.delete(&path).await {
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
        self.rt.block_on(async {
            // Dedup: a HEAD on the content-addressed key. Present ⇒ skip the PUT.
            match self.store.head(&path).await {
                Ok(_) => Ok((digest.clone(), false)),
                Err(object_store::Error::NotFound { .. }) => {
                    self.store
                        .put(&path, bytes.to_vec().into())
                        .await
                        .map_err(|e| e.to_string())?;
                    Ok((digest.clone(), true))
                }
                Err(e) => Err(e.to_string()),
            }
        })
    }

    fn get_chunk(&self, digest: &str) -> Result<Option<Vec<u8>>, String> {
        super::store::validate_digest(digest)?;
        let path = self.chunk_path(digest);
        self.rt.block_on(async {
            match self.store.head(&path).await {
                Ok(meta) if meta.size > super::store::MAX_BLOB_CHUNK_BYTES as u64 => {
                    return Err("stored blob chunk exceeds resource limits".to_string());
                }
                Ok(_) => {}
                Err(object_store::Error::NotFound { .. }) => return Ok(None),
                Err(error) => return Err(error.to_string()),
            }
            match self.store.get(&path).await {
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
    // spec: MEDULLA-DURABLE-KERNEL-R881.3
    #[test]
    fn the_chunk_client_builds_without_a_process_default_provider() {
        assert!(rustls::crypto::CryptoProvider::get_default().is_none());
        super::s3_chunk_client("chunks".to_string(), None)
            .expect("the chunk client builds over the explicit TLS configuration");
        assert!(
            rustls::crypto::CryptoProvider::get_default().is_none(),
            "building the chunk client installs no process default provider"
        );
        let missing = std::path::Path::new("/nonexistent/operator-ca.pem");
        let Err(refusal) = super::s3_chunk_client("chunks".to_string(), Some(missing)) else {
            panic!("an unreadable operator CA file refuses");
        };
        assert!(refusal.contains("OUTBOUND_TLS_CA_UNREADABLE"), "{refusal}");
    }
}
