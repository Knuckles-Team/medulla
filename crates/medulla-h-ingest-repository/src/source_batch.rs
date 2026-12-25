//! Native, tenant-scoped SQL source append through the existing owner gate.
//! The typed result reports inserted rows and the provider checkpoint; this is
//! not CRUD synchronization, upsert, deletion, or rehydration.
//!
//! Descriptor and mapping bytes are inert provenance content, not provider
//! credentials or permission to execute a mapping. The verified carrier and
//! existing SQL INSERT grants authorize publication into an existing table.
//! RLS submissions must supply the exact verified agent stamp explicitly; this
//! path never converts typed cells through JSON or silently rewrites the request.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use medulla_protocol_types_result_contract::{
    storage_wire::SqlSourceBatchRequest, storage_wire::SqlSourceBatchResult,
};
use medulla_table_store::tables::TableStore;
use medulla_types_contract::contract::{Digest256, Nonce};
use tokio::sync::RwLock;

use medulla_protocol_types::mutation_batch::MutationBatch;
use medulla_protocol_types_result_contract::support_04::Response;
use medulla_protocol_types_result_contract::support_04::ResultPayload;
use medulla_server_api::state::ServerState;
use medulla_server_api_knob_config::authority_context::VerifiedRequestContext;
use medulla_server_api_knob_config::carrier::CarrierAuthority;

mod authorization;
#[cfg(test)]
mod tests;

pub async fn handle(
    state: &Arc<RwLock<ServerState>>,
    req_id: u64,
    verified: &VerifiedRequestContext,
    request: SqlSourceBatchRequest,
) -> Response {
    let authority = match CarrierAuthority::from_verified(verified) {
        Ok(authority) => authority,
        Err(error) => return Response::err(req_id, error),
    };
    if !authority.can_write() {
        return Response::err(
            req_id,
            "ACCESS_DENIED: SQL source publication requires kg:write",
        );
    }
    let persist_dir = match persist_directory(state).await {
        Ok(directory) => directory,
        Err(error) => return Response::err(req_id, error),
    };
    let attempt_nonce = verified.attempt_nonce();
    let now_ms = medulla_kernel::kernel::dispatch_support::authoritative_now_ms();
    let cluster_active = medulla_server_auth::sql_catalog_acl::source_ordering_cluster_active(
        state.read().await.raft_node_configured,
    );
    let result = run_publication_job(move || {
        publish(
            req_id,
            &authority,
            attempt_nonce,
            request,
            &persist_dir,
            now_ms,
            cluster_active,
        )
    })
    .await;
    match result {
        Ok(result) => Response::ok(
            req_id,
            ResultPayload::of::<medulla_protocol_types::result_contract::storage::SqlSourceBatch>(
                result,
            ),
        ),
        Err(error) => Response::err(req_id, error),
    }
}

async fn persist_directory(state: &Arc<RwLock<ServerState>>) -> Result<PathBuf, String> {
    state
        .read()
        .await
        .persist_dir
        .as_ref()
        .map(PathBuf::from)
        .ok_or_else(|| {
            "SQL source publication requires the configured persistence directory".to_string()
        })
}

/// The blocking job owns the admitted lifecycle. Cancelling its waiter does not
/// cancel a running write or acknowledge an unfinished commit. Panic details are
/// intentionally absent from the response because they can contain source data.
async fn run_publication_job<T, F>(job: F) -> Result<T, String>
where
    T: Send + 'static,
    F: FnOnce() -> Result<T, String> + Send + 'static,
{
    tokio::task::spawn_blocking(medulla_kernel::kernel::dispatch_support::carry_engine_clock(job))
        .await
        .map_err(|_| "SQL source publication task failed".to_string())?
}

fn publish(
    req_id: u64,
    authority: &CarrierAuthority,
    attempt_nonce: Option<Nonce>,
    request: SqlSourceBatchRequest,
    persist_dir: &Path,
    now_ms: u64,
    cluster_active: bool,
) -> Result<SqlSourceBatchResult, String> {
    if !authority.can_write() {
        return Err("ACCESS_DENIED: SQL source publication requires kg:write".into());
    }
    // LocalOnly is refused before opening or mutating a SQL owner in active Raft.
    medulla_server_auth::sql_catalog_acl::with_source_authority_write_under(
        cluster_active,
        persist_dir,
        authority,
        |source| {
            authorization::authorize_source_insert(source, authority, &request)?;
            let store = medulla_server_auth::sql_tables::tenant_table_store(
                authority.tenant_scope(),
                persist_dir,
            )?;
            let batch = compile_batch(&store, req_id, authority, attempt_nonce, request, now_ms)?;
            let committed = store.commit_source_batch(&batch, now_ms)?;
            let bytes = committed
                .record
                .result_msgpack
                .as_deref()
                .ok_or_else(|| "committed SQL source publication has no result".to_string())?;
            medulla_storage_recovery::codec::decode_ledger_record(bytes)
        },
    )
}

fn compile_batch(
    store: &TableStore,
    req_id: u64,
    authority: &CarrierAuthority,
    attempt_nonce: Option<Nonce>,
    request: SqlSourceBatchRequest,
    now_ms: u64,
) -> Result<MutationBatch, String> {
    let scope = publication_scope(authority, &request)?;
    medulla_server_auth::sql_tables::SqlOwnerMutation {
        authority,
        kind: "sql-source",
        scope: &scope,
        request_id: req_id,
        attempt_nonce,
        created_at_ms: now_ms,
    }
    .compile(store, |context| {
        medulla_server_api::batch_compile::compile_sql_source_batch(context, request)
    })
}

fn publication_scope(
    authority: &CarrierAuthority,
    request: &SqlSourceBatchRequest,
) -> Result<String, String> {
    let batch = request.as_batch();
    let identity = Digest256::framed(
        b"eg/sql-source-publication-scope",
        &[
            batch.source.as_str().as_bytes(),
            batch.partition.as_str().as_bytes(),
            batch.table.as_str().as_bytes(),
        ],
    )?;
    Ok(authority.namespace("sql-source", &identity.to_hex()))
}
