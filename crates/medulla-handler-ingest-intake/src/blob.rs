//! Streamed content-addressed BLOB handler (CONCEPT:MEDULLA-KG.storage.blob-namespace).
//!
//! Owns the `Blob*` methods. These are STATEFUL (they drive
//! [`ServerState::blob`](medulla_server_api::state::ServerState) — the CAS chunk store + the
//! open upload/fetch cursors), so like the OCC-txn handler they take `state`. The
//! CAS operations touch redb (an fsync per durable commit), so every store call
//! runs on the BLOCKING pool — never the async reactor — so a large media transfer
//! cannot stall unrelated requests.
//!
//! The blob substrate is NOT graph-scoped: a content-addressed blob is keyed by
//! its digest, not a graph, and the same blob may be referenced by `:Media` nodes
//! across graphs. So these route at the top of dispatch (next to the txn methods),
//! before the per-graph chain.

use medulla_server_blob::blob::BlobStateExt;
use std::sync::Arc;

use tokio::sync::RwLock;

use medulla_method_contract::contract::Nonce;
use medulla_method_contract::engine_hold_machine::EngineWork;
use medulla_persistence::AsRedb;
use medulla_protocol_contracts::support_04::Response;
use medulla_protocol_contracts::support_04::ResultPayload;
use medulla_protocol_types::mutation_batch::MutationBatch;
use medulla_protocol_types::protocol::Method;
use medulla_protocol_types::result_contract::storage as results;
use medulla_server_api::state::ServerState;
use medulla_server_blob::blob::media;
use medulla_server_blob::blob::store;
use medulla_server_blob::blob::BlobCursors;
use medulla_server_request_context::carrier::CarrierAuthority;

/// The tenant's lane for blob writes: held from the version read of the batch until the
/// commit returns.
async fn blob_write_lane(authority: &CarrierAuthority) -> tokio::sync::OwnedMutexGuard<()> {
    medulla_server_request_context::routed_write_coalescer::lock_native_writes(
        "blob-cas",
        authority.tenant_scope(),
    )
    .await
}

/// Attempts of one blob commit: writers inside the engine commit to the same counter
/// without the lane.
const BLOB_COMMIT_ATTEMPTS: u32 = 3;

/// Build the batch and commit it in the tenant's blob lane, again with a new batch while the
/// commit lost the version to a writer outside the lane (MEDULLA-DURABLE-KERNEL-R925). The
/// lane moves into the blocking task, which outlives a cancelled request.
async fn commit_in_lane<T, C>(
    req_id: u64,
    authority: &CarrierAuthority,
    compile: impl Fn() -> Result<(MutationBatch, u64), String>,
    commit: C,
) -> Result<Result<T, String>, Box<Response>>
where
    T: Send + 'static,
    C: Fn(&MutationBatch, u64) -> Result<T, String> + Send + Sync + 'static,
{
    let mut lane = blob_write_lane(authority).await;
    let commit = Arc::new(commit);
    let mut attempt = 1;
    loop {
        let (batch, now) = match compile() {
            Ok(compiled) => compiled,
            Err(error) => return Ok(Err(error)),
        };
        let task = Arc::clone(&commit);
        let (result, held) = run_blocking(req_id, move || (task(&batch, now), lane))
            .await
            .map_err(Box::new)?;
        lane = held;
        match result {
            Err(error) if attempt < BLOB_COMMIT_ATTEMPTS && error.contains("WRITE_CONFLICT:") => {
                attempt += 1;
            }
            other => return Ok(other),
        }
    }
}

/// Handle the blob methods. Returns `Err(method)` for any non-blob method so the
/// dispatch chain falls through (routing convention). When the engine is built
/// `--features blob` but the substrate is disabled (no persist dir), the methods
/// return an explicit error rather than panicking.
// Err(Method) is the router's by-value fall-through; boxing allocates per unclaimed request (precedent: medulla-handler-compute's router modules).
#[allow(clippy::result_large_err)]
pub async fn try_handle(
    state: &Arc<RwLock<ServerState>>,
    req_id: u64,
    authority: &CarrierAuthority,
    attempt_nonce: Option<Nonce>,
    method: Method,
) -> Result<Response, Method> {
    // Pull the cursors handle once (cheap clone of the Arc) so we don't hold the
    // ServerState read lock across the blocking store calls.
    let resolved = resolve_cursors(state, req_id, &method).await;
    let Ok(cursors) = resolved else {
        return resolved.err().unwrap();
    };

    let original_method = method.clone();
    match method {
        Method::BlobBegin { chunk_size } => {
            handle_blob_begin(
                &cursors,
                req_id,
                authority,
                attempt_nonce,
                &original_method,
                chunk_size,
            )
            .await
        }

        Method::BlobChunkPut { cursor, data } => {
            handle_blob_chunk_put(
                &cursors,
                req_id,
                authority,
                attempt_nonce,
                &original_method,
                cursor,
                data,
            )
            .await
        }

        Method::BlobCommit { cursor } => {
            handle_blob_commit(
                &cursors,
                req_id,
                authority,
                attempt_nonce,
                &original_method,
                cursor,
            )
            .await
        }

        Method::BlobFetchBegin { digest } => {
            handle_blob_fetch_begin(&cursors, req_id, authority, digest).await
        }

        Method::BlobChunkGet { cursor, idx } => {
            handle_blob_chunk_get(&cursors, req_id, authority, cursor, idx).await
        }

        Method::BlobFetchEnd { cursor } => {
            Ok(handle_blob_fetch_end(&cursors, req_id, authority, cursor))
        }

        Method::BlobRef { digest } => {
            handle_blob_ref(
                &cursors,
                req_id,
                authority,
                attempt_nonce,
                &original_method,
                digest,
            )
            .await
        }

        Method::BlobUnref { digest } => {
            handle_blob_unref(
                &cursors,
                req_id,
                authority,
                attempt_nonce,
                &original_method,
                digest,
            )
            .await
        }

        Method::BlobGc => {
            handle_blob_gc(
                state,
                &cursors,
                req_id,
                authority,
                attempt_nonce,
                &original_method,
            )
            .await
        }

        Method::MediaPut { media_type, data } => {
            handle_media_put(
                &cursors,
                req_id,
                authority,
                attempt_nonce,
                &original_method,
                &media_type,
                data,
            )
            .await
        }

        Method::MediaGet { digest } => handle_media_get(&cursors, req_id, authority, digest).await,

        Method::MediaTombstone { digest } => {
            handle_media_tombstone(
                &cursors,
                req_id,
                authority,
                attempt_nonce,
                &original_method,
                digest,
            )
            .await
        }

        other => Err(other),
    }
}

/// Resolve the blob CAS cursors handle for `method`, or the final routing/error
/// outcome when the substrate is disabled (no persist dir configured): a blob
/// method gets an explicit error response, any other method falls through the
/// dispatch chain via `Err(method)` (routing convention).
// Err(Method) is the router's by-value fall-through; boxing allocates per unclaimed request (precedent: medulla-handler-compute's router modules).
#[allow(clippy::result_large_err)]
async fn resolve_cursors(
    state: &Arc<RwLock<ServerState>>,
    req_id: u64,
    method: &Method,
) -> Result<Arc<BlobCursors>, Result<Response, Method>> {
    let s = state.read().await;
    match s.blob_cursors() {
        Some(cursors) => Ok(cursors.clone()),
        None if is_blob_method(method) => Err(Ok(Response::err(
            req_id,
            "Blob substrate disabled (no persist dir configured)",
        ))),
        None => Err(Err(method.clone())),
    }
}

/// Compile the durable `BlobBegin` batch against the reserved cursor id `proposed`.
///
/// BUG A2 (2026-08-12): `BlobBegin`'s `Method` payload carries no upload
/// identity of its own (it is the call that MINTS one), so the durable
/// idempotency key must use the freshly allocated cursor id, never `req_id`.
/// See `compile_blob_batch_at`'s doc for the full mechanism.
fn compile_begin_batch(
    cursors: &BlobCursors,
    proposed: u64,
    authority: &CarrierAuthority,
    method: &Method,
    attempt_nonce: Option<Nonce>,
) -> Result<(MutationBatch, u64), String> {
    let expected = cursors.store.mutation_version(
        authority.tenant_scope(),
        &authority.namespace("blob-cas", "control"),
    )?;
    let now = medulla_kernel::kernel::dispatch_support::authoritative_now_ms();
    medulla_server_ops::api::ingest::compile_blob_batch_at_with_nonce(
        cursors.store.as_ref(),
        proposed,
        authority,
        method,
        expected,
        now,
        attempt_nonce,
    )
}

// Err(Method) is the router's by-value fall-through; boxing allocates per unclaimed request (precedent: medulla-handler-compute's router modules).
#[allow(clippy::result_large_err)]
async fn handle_blob_begin(
    cursors: &BlobCursors,
    req_id: u64,
    authority: &CarrierAuthority,
    attempt_nonce: Option<Nonce>,
    method: &Method,
    chunk_size: u32,
) -> Result<Response, Method> {
    let chunk_size = if chunk_size == 0 {
        store::DEFAULT_CHUNK_SIZE as u32
    } else {
        chunk_size
    };
    let proposed = match cursors.allocate_upload_id() {
        Ok(proposed) => proposed,
        Err(error) => return Ok(Response::err(req_id, error)),
    };
    let store = cursors.store.clone();
    let owner_scope = authority.owner_scope().to_string();
    let committed = commit_in_lane(
        req_id,
        authority,
        || compile_begin_batch(cursors, proposed, authority, method, attempt_nonce),
        move |batch, now| store.begin_upload_batch(proposed, chunk_size, &owner_scope, batch, now),
    )
    .await;
    let id = match committed {
        Ok(Ok(id)) => id,
        Ok(Err(error)) => return Ok(Response::err(req_id, error)),
        Err(response) => return Ok(*response),
    };
    if let Err(error) = restore_committed_upload(cursors, id) {
        return Ok(Response::err(req_id, error));
    }
    Ok(Response::ok(
        req_id,
        ResultPayload::scalar::<results::BlobBegin>(id),
    ))
}

// Err(Method) is the router's by-value fall-through; boxing allocates per unclaimed request (precedent: medulla-handler-compute's router modules).
#[allow(clippy::result_large_err)]
async fn handle_blob_chunk_put(
    cursors: &BlobCursors,
    req_id: u64,
    authority: &CarrierAuthority,
    attempt_nonce: Option<Nonce>,
    method: &Method,
    cursor: u64,
    data: Vec<u8>,
) -> Result<Response, Method> {
    if let Err(error) = ensure_upload_owner(cursors, cursor, authority.owner_scope()) {
        return Ok(Response::err(req_id, error));
    }
    let store = cursors.store.clone();
    let put = commit_in_lane(
        req_id,
        authority,
        || {
            medulla_server_ops::api::ingest::compile_blob_batch_with_nonce(
                cursors.store.as_ref(),
                req_id,
                authority,
                method,
                attempt_nonce,
            )
        },
        move |batch, now| store.put_upload_chunk_batch(cursor, &data, batch, now),
    )
    .await;
    let (_digest, count) = match put {
        Ok(Ok(result)) => result,
        Ok(Err(error)) => return Ok(Response::err(req_id, error)),
        Err(response) => return Ok(*response),
    };
    Ok(chunk_put_response(cursors, req_id, cursor, count))
}

// Err(Method) is the router's by-value fall-through; boxing allocates per unclaimed request (precedent: medulla-handler-compute's router modules).
#[allow(clippy::result_large_err)]
async fn handle_blob_commit(
    cursors: &BlobCursors,
    req_id: u64,
    authority: &CarrierAuthority,
    attempt_nonce: Option<Nonce>,
    method: &Method,
    cursor: u64,
) -> Result<Response, Method> {
    if let Err(error) = ensure_upload_owner(cursors, cursor, authority.owner_scope()) {
        return Ok(Response::err(req_id, error));
    }
    let store = cursors.store.clone();
    let committed = commit_in_lane(
        req_id,
        authority,
        || {
            medulla_server_ops::api::ingest::compile_blob_batch_with_nonce(
                cursors.store.as_ref(),
                req_id,
                authority,
                method,
                attempt_nonce,
            )
        },
        move |batch, now| store.commit_upload_batch(cursor, batch, now),
    )
    .await;
    match committed {
        Ok(Ok(digest)) => {
            cursors.finish_upload(cursor);
            Ok(Response::ok(
                req_id,
                ResultPayload::scalar::<results::BlobCommit>(digest),
            ))
        }
        Ok(Err(error)) => Ok(Response::err(req_id, error)),
        Err(response) => Ok(*response),
    }
}

// Err(Method) is the router's by-value fall-through; boxing allocates per unclaimed request (precedent: medulla-handler-compute's router modules).
#[allow(clippy::result_large_err)]
async fn handle_blob_fetch_begin(
    cursors: &BlobCursors,
    req_id: u64,
    authority: &CarrierAuthority,
    digest: String,
) -> Result<Response, Method> {
    let store = cursors.store.clone();
    let manifest = run_blocking(req_id, move || store.get_manifest(&digest)).await;
    match manifest {
        Ok(Ok(Some(manifest))) if manifest.owner_scope == authority.owner_scope() => {
            let (cursor, chunks) = cursors.open_fetch(manifest);
            Ok(Response::ok(
                req_id,
                // A two-element id list keeps the wire simple; the client splits it.
                ResultPayload::of_ref::<results::BlobFetchBegin>(&(cursor, chunks)),
            ))
        }
        Ok(Ok(Some(_))) | Ok(Ok(None)) => {
            medulla_kernel::metrics::process().access_denied();
            Ok(Response::err(req_id, "BLOB_NOT_FOUND: unknown blob digest"))
        }
        Ok(Err(error)) => Ok(Response::err(req_id, error)),
        Err(response) => Ok(response),
    }
}

// Err(Method) is the router's by-value fall-through; boxing allocates per unclaimed request (precedent: medulla-handler-compute's router modules).
#[allow(clippy::result_large_err)]
async fn handle_blob_chunk_get(
    cursors: &BlobCursors,
    req_id: u64,
    authority: &CarrierAuthority,
    cursor: u64,
    idx: u32,
) -> Result<Response, Method> {
    if let Err(error) = cursors.authorize_fetch(cursor, authority.owner_scope()) {
        return Ok(Response::err(req_id, error));
    }
    let digest = match cursors.fetch_chunk_digest(cursor, idx) {
        Ok(digest) => digest,
        Err(error) => return Ok(Response::err(req_id, error)),
    };
    let store = cursors.store.clone();
    let fetched = run_blocking(req_id, move || store.get_chunk(&digest)).await;
    match fetched {
        // A chunk is arbitrary binary, not a packed map. Wrap it as a Raw
        // MessagePack `bin` so the client recovers the exact bytes.
        Ok(Ok(Some(bytes))) => Ok(Response::ok(
            req_id,
            ResultPayload::of_dynamic::<results::BlobChunkGet, _>(&serde_bytes::Bytes::new(&bytes)),
        )),
        Ok(Ok(None)) => Ok(Response::err(req_id, "chunk missing from CAS")),
        Ok(Err(error)) => Ok(Response::err(req_id, error)),
        Err(response) => Ok(response),
    }
}

// `Response`, not `Result<Response, Method>`: this handler is only ever reached for
// `Method::BlobFetchEnd` (already matched by the caller) and never falls through the
// dispatch chain, so an `Err(Method)` arm can never be constructed here. Clippy's
// `result_large_err` correctly flags a `Method` (an enum whose largest variant carries
// full request payloads) in an `Err` position that is dead weight on every call.
fn handle_blob_fetch_end(
    cursors: &BlobCursors,
    req_id: u64,
    authority: &CarrierAuthority,
    cursor: u64,
) -> Response {
    if let Err(error) = cursors.authorize_fetch(cursor, authority.owner_scope()) {
        return Response::err(req_id, error);
    }
    cursors.close_fetch(cursor);
    Response::ok(req_id, ResultPayload::scalar::<results::BlobFetchEnd>(true))
}

// Err(Method) is the router's by-value fall-through; boxing allocates per unclaimed request (precedent: medulla-handler-compute's router modules).
#[allow(clippy::result_large_err)]
async fn handle_blob_ref(
    cursors: &BlobCursors,
    req_id: u64,
    authority: &CarrierAuthority,
    attempt_nonce: Option<Nonce>,
    method: &Method,
    digest: String,
) -> Result<Response, Method> {
    handle_blob_ref_op::<results::BlobRef>(
        cursors,
        req_id,
        authority,
        attempt_nonce,
        method,
        digest,
        store::HolderChange::owner_acquire,
    )
    .await
}

// Err(Method) is the router's by-value fall-through; boxing allocates per unclaimed request (precedent: medulla-handler-compute's router modules).
#[allow(clippy::result_large_err)]
async fn handle_blob_unref(
    cursors: &BlobCursors,
    req_id: u64,
    authority: &CarrierAuthority,
    attempt_nonce: Option<Nonce>,
    method: &Method,
    digest: String,
) -> Result<Response, Method> {
    handle_blob_ref_op::<results::BlobUnref>(
        cursors,
        req_id,
        authority,
        attempt_nonce,
        method,
        digest,
        store::HolderChange::owner_release,
    )
    .await
}

/// Validate ownership and resolve the caller's named holder change.
///
/// The caller's reference is held under its own owner scope, so a retry or a
/// replay of the same reference is one holder row, never a second count.
fn prepare_blob_ref_op(
    cursors: &BlobCursors,
    authority: &CarrierAuthority,
    digest: &str,
    change: fn(&str, &str) -> Result<store::HolderChange, String>,
) -> Result<store::HolderChange, String> {
    ensure_blob_owner(cursors, digest, authority.owner_scope())?;
    change(digest, authority.owner_scope())
}

// Err(Method) is the router's by-value fall-through; boxing allocates per unclaimed request (precedent: medulla-handler-compute's router modules).
#[allow(clippy::result_large_err)]
async fn handle_blob_ref_op<M>(
    cursors: &BlobCursors,
    req_id: u64,
    authority: &CarrierAuthority,
    attempt_nonce: Option<Nonce>,
    method: &Method,
    digest: String,
    change: fn(&str, &str) -> Result<store::HolderChange, String>,
) -> Result<Response, Method>
where
    M: medulla_protocol_contracts::result_contract::MethodResult<Body = u64>,
    M::Encoding: medulla_protocol_contracts::result_contract::EncodeScalar<u64>,
{
    let change = match prepare_blob_ref_op(cursors, authority, &digest, change) {
        Ok(change) => change,
        Err(error) => return Ok(Response::err(req_id, error)),
    };
    let store = cursors.store.clone();
    let counted = commit_in_lane(
        req_id,
        authority,
        || {
            medulla_server_ops::api::ingest::compile_blob_batch_with_nonce(
                cursors.store.as_ref(),
                req_id,
                authority,
                method,
                attempt_nonce,
            )
        },
        move |batch, now| {
            store
                .holder_batch(&change, batch, now)
                .map(|outcome| outcome.holders)
        },
    )
    .await;
    match counted {
        Ok(Ok(n)) => Ok(Response::ok(req_id, ResultPayload::scalar::<M>(n))),
        Ok(Err(error)) => Ok(Response::err(req_id, error)),
        Err(response) => Ok(*response),
    }
}

/// `MediaPut` (MEDULLA-MEDIA-VOCAB-R657.1): one chunk of the CAS keyed by the SHA-256 of the
/// bytes, held by the verified tenant's media holder in one native blob batch. Identical bytes are
/// the same chunk and the same holder, so a repeated put changes nothing.
// Err(Method) is the router's by-value fall-through; boxing allocates per unclaimed request (precedent: medulla-handler-compute's router modules).
#[allow(clippy::result_large_err)]
async fn handle_media_put(
    cursors: &BlobCursors,
    req_id: u64,
    authority: &CarrierAuthority,
    attempt_nonce: Option<Nonce>,
    method: &Method,
    media_type: &str,
    data: Vec<u8>,
) -> Result<Response, Method> {
    let max_bytes = medulla_server_request_context::knob_config::knobs().media_max_bytes;
    if let Err(error) = media::validate_put(media_type, &data, max_bytes) {
        return Ok(Response::err(req_id, error));
    }
    let digest = store::hex_digest(&data);
    let change = match media::media_holder(authority.tenant_scope(), &digest).and_then(|holder| {
        store::HolderChange::acquire(&digest, holder, store::ENGINE_BLOB_OWNER_SCOPE)
    }) {
        Ok(change) => change,
        Err(error) => return Ok(Response::err(req_id, error)),
    };
    let store = cursors.store.clone();
    let stored = commit_in_lane(
        req_id,
        authority,
        || {
            medulla_server_ops::api::ingest::compile_blob_batch_with_nonce(
                cursors.store.as_ref(),
                req_id,
                authority,
                method,
                attempt_nonce,
            )
        },
        move |batch, now| {
            store.put_chunk(&data)?;
            store.holder_batch(&change, batch, now)?;
            Ok::<String, String>(digest.clone())
        },
    )
    .await;
    match stored {
        Ok(Ok(digest)) => Ok(Response::ok(
            req_id,
            ResultPayload::scalar::<results::MediaPut>(digest),
        )),
        Ok(Err(error)) => Ok(Response::err(req_id, error)),
        Err(response) => Ok(*response),
    }
}

/// `MediaGet` (MEDULLA-MEDIA-VOCAB-R657.2): the bytes of one object the verified tenant holds.
/// Every unreadable digest is the one `MEDIA_NOT_FOUND` refusal.
// Err(Method) is the router's by-value fall-through; boxing allocates per unclaimed request (precedent: medulla-handler-compute's router modules).
#[allow(clippy::result_large_err)]
async fn handle_media_get(
    cursors: &BlobCursors,
    req_id: u64,
    authority: &CarrierAuthority,
    digest: String,
) -> Result<Response, Method> {
    let store = cursors.store.clone();
    let tenant = authority.tenant_scope().to_string();
    let read = run_blocking(req_id, move || {
        media::read_media(store.as_ref(), &tenant, &digest)
    })
    .await;
    match read {
        Ok(Ok(bytes)) => Ok(Response::ok(
            req_id,
            ResultPayload::of_dynamic::<results::MediaGet, _>(&serde_bytes::Bytes::new(&bytes)),
        )),
        Ok(Err(error)) => Ok(Response::err(req_id, error)),
        Err(response) => Ok(response),
    }
}

/// `MediaTombstone` (MEDULLA-MEDIA-VOCAB-R657.3): release the verified tenant's hold of one object.
// Err(Method) is the router's by-value fall-through; boxing allocates per unclaimed request (precedent: medulla-handler-compute's router modules).
#[allow(clippy::result_large_err)]
async fn handle_media_tombstone(
    cursors: &BlobCursors,
    req_id: u64,
    authority: &CarrierAuthority,
    attempt_nonce: Option<Nonce>,
    method: &Method,
    digest: String,
) -> Result<Response, Method> {
    // A malformed digest holds nothing, so the release is the same no-op as for an absent one.
    if !media::is_sha256_hex(&digest) {
        return Ok(Response::ok(
            req_id,
            ResultPayload::scalar::<results::MediaTombstone>(false),
        ));
    }
    let change = match media::media_holder(authority.tenant_scope(), &digest)
        .and_then(|holder| store::HolderChange::release(&digest, holder))
    {
        Ok(change) => change,
        Err(error) => return Ok(Response::err(req_id, error)),
    };
    let store = cursors.store.clone();
    let released = commit_in_lane(
        req_id,
        authority,
        || {
            medulla_server_ops::api::ingest::compile_blob_batch_with_nonce(
                cursors.store.as_ref(),
                req_id,
                authority,
                method,
                attempt_nonce,
            )
        },
        move |batch, now| {
            store
                .holder_batch(&change, batch, now)
                .map(|outcome| outcome.changed)
        },
    )
    .await;
    match released {
        Ok(Ok(changed)) => Ok(Response::ok(
            req_id,
            ResultPayload::scalar::<results::MediaTombstone>(changed),
        )),
        Ok(Err(error)) => Ok(Response::err(req_id, error)),
        Err(response) => Ok(*response),
    }
}

// Err(Method) is the router's by-value fall-through; boxing allocates per unclaimed request (precedent: medulla-handler-compute's router modules).
#[allow(clippy::result_large_err)]
async fn handle_blob_gc(
    state: &Arc<RwLock<ServerState>>,
    cursors: &BlobCursors,
    req_id: u64,
    authority: &CarrierAuthority,
    attempt_nonce: Option<Nonce>,
    method: &Method,
) -> Result<Response, Method> {
    if let Err(error) = authority.require_admin("blob garbage collection") {
        return Ok(Response::err(req_id, error));
    }
    let (backend, hold) = {
        let state = state.read().await;
        (state.persistence.clone(), state.hold.clone())
    };
    // The engine that the store was copied from still names objects that this store does not
    // (MEDULLA-DURABLE-KERNEL-R862.26).
    if cursors.store.outside_place().is_some() {
        if let Err(refusal) = hold.refuse(EngineWork::ObjectRoot) {
            return Ok(Response::err(req_id, refusal));
        }
    }
    let _deleting = match backend.as_ref().and_then(|backend| backend.as_redb()) {
        Some(backend) => match backend.start_file_deletion() {
            Ok(deleting) => Some(deleting),
            Err(error) => return Ok(Response::err(req_id, error)),
        },
        None => None,
    };
    let store = cursors.store.clone();
    let request = store::SweepRequest::new(store::GcOwnerScope::AllOwners, cursors.retention());
    let swept = commit_in_lane(
        req_id,
        authority,
        || {
            medulla_server_ops::api::ingest::compile_blob_batch_with_nonce(
                cursors.store.as_ref(),
                req_id,
                authority,
                method,
                attempt_nonce,
            )
        },
        move |batch, now| store.sweep_batch(&request, batch, now),
    )
    .await;
    match swept {
        Ok(Ok(stats)) => Ok(Response::ok(
            req_id,
            ResultPayload::of_ref::<results::BlobGc>(&(
                stats.blobs_reclaimed,
                stats.chunks_reclaimed,
            )),
        )),
        Ok(Err(error)) => Ok(Response::err(req_id, error)),
        Err(response) => Ok(*response),
    }
}

fn restore_committed_upload(cursors: &BlobCursors, id: u64) -> Result<(), String> {
    match cursors.store.load_upload(id)? {
        Some(manifest) => cursors.restore_upload_manifest(id, manifest),
        None => Err("committed blob upload cursor is missing".to_string()),
    }
}

fn chunk_put_response(cursors: &BlobCursors, req_id: u64, cursor: u64, count: u32) -> Response {
    match cursors.store.load_upload(cursor) {
        Ok(Some(manifest)) => match cursors.restore_upload_manifest(cursor, manifest) {
            Ok(()) => Response::ok(
                req_id,
                ResultPayload::scalar::<results::BlobChunkPut>(count as u64),
            ),
            Err(error) => Response::err(req_id, error),
        },
        Ok(None) => Response::err(req_id, "durable upload cursor is missing"),
        Err(error) => Response::err(req_id, error),
    }
}

/// Bind direct/replayed chunk operations to the durable upload owner. A process
/// restart may empty the serving cursor map, so recover only a manifest whose
/// durable owner exactly matches this verified caller.
fn ensure_upload_owner(
    cursors: &BlobCursors,
    cursor: u64,
    owner_scope: &str,
) -> Result<(), String> {
    if cursors.authorize_upload(cursor, owner_scope).is_ok() {
        return Ok(());
    }
    let manifest = cursors
        .store
        .load_upload(cursor)?
        .filter(|manifest| manifest.owner_scope == owner_scope)
        .ok_or_else(|| "CURSOR_INVALID: unknown upload cursor".to_string())?;
    cursors.restore_upload_manifest(cursor, manifest)?;
    cursors.authorize_upload(cursor, owner_scope)
}

fn ensure_blob_owner(cursors: &BlobCursors, digest: &str, owner_scope: &str) -> Result<(), String> {
    match cursors.store.get_manifest(digest)? {
        Some(manifest) if manifest.owner_scope == owner_scope => Ok(()),
        _ => {
            medulla_kernel::metrics::process().access_denied();
            Err("BLOB_NOT_FOUND: unknown blob digest".to_string())
        }
    }
}

/// Run a CAS store call on the blocking pool; an `Err(Response)` is a pool-join
/// failure surfaced as a server error.
// Err carries the protocol Response verbatim; boxing ripples through callers (precedent: medulla-handler-compute).
#[allow(clippy::result_large_err)]
async fn run_blocking<T, F>(req_id: u64, f: F) -> Result<T, Response>
where
    T: Send + 'static,
    F: FnOnce() -> T + Send + 'static,
{
    medulla_kernel::kernel::dispatch_support::spawn_blocking(f)
        .await
        .map_err(|e| Response::err(req_id, format!("blob task join error: {e}")))
}

/// Whether `method` is one of the Blob* variants (used to decide whether a disabled
/// substrate should error vs. fall through).
fn is_blob_method(method: &Method) -> bool {
    matches!(
        method,
        Method::BlobBegin { .. }
            | Method::BlobChunkPut { .. }
            | Method::BlobCommit { .. }
            | Method::BlobFetchBegin { .. }
            | Method::BlobChunkGet { .. }
            | Method::BlobFetchEnd { .. }
            | Method::BlobRef { .. }
            | Method::BlobUnref { .. }
            | Method::BlobGc
            | Method::MediaPut { .. }
            | Method::MediaGet { .. }
            | Method::MediaTombstone { .. }
    )
}
