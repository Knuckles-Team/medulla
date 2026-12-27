//! The engine finishes a sealed transaction that its caller did not see end
//! (MEDULLA-DURABLE-KERNEL-R034.2).
//!
//! The plan was judged when it was sealed. It is opened with the digest check of every retry and
//! commits through the path of a retry, under the lock of its receipt, so a caller who repeats at
//! the same time waits and gets the same answer.

use super::*;
use medulla_kernel::kernel::dispatch_support::finish_admitted_write;
use medulla_persistence::AsRedb;
use medulla_protocol_types::mutation_batch::{MutationBatchRecord, MutationBatchStatus};
use medulla_server_api::api::persistence::PersistenceBackend;
use medulla_server_api::sealed_write::{SealedCaller, SealedProgress};
use medulla_server_ops::api::admin::saga;

type Backend = Arc<dyn PersistenceBackend>;

/// Whether `record` is the receipt of a transaction.
pub fn is_transaction(record: &MutationBatchRecord) -> bool {
    transaction_plan_digest(&record.batch).is_ok()
}

/// The caller the plan of the open receipt `record` was sealed for.
pub fn sealed_caller(
    backend: &Backend,
    record: &MutationBatchRecord,
) -> Result<SealedCaller, String> {
    let caller = GraphTxnState::sealed_caller(&opened_plan(backend, record)?)?;
    if caller.principal != record.committing_actor()? {
        return Err("the sealed plan names another principal than its receipt".to_string());
    }
    Ok(caller)
}

fn opened_plan(backend: &Backend, record: &MutationBatchRecord) -> Result<Vec<u8>, String> {
    let redb = backend.as_redb().ok_or_else(no_store)?;
    let sealed = medulla_transaction::read_private_payload(
        &redb.admin_mutations_read()?,
        &record.batch.batch_id,
    )?
    .ok_or_else(|| "the receipt holds no sealed plan".to_string())?;
    redb.transaction_recovery_cipher()
        .ok_or_else(|| "the key of sealed plans is not configured".to_string())?
        .unseal(&sealed)
}

/// Which graphs of the open receipt `record` have its commit.
pub async fn progress(
    backend: &Backend,
    record: &MutationBatchRecord,
) -> Result<SealedProgress, String> {
    let plan = opened_plan(backend, record)?;
    let txn = GraphTxnState::decode_recovery_plan(&plan, String::new())?;
    let mut progress = SealedProgress::default();
    for graph in txn.touched_graphs() {
        match committed_part(backend, &record.batch.batch_id, &txn, &graph).await {
            Ok(Some(_)) => progress.written.push(graph),
            _ => progress.missing.push(graph),
        }
    }
    Ok(progress)
}

/// The receipt under which `graph` has its part of `txn`.
async fn committed_part(
    backend: &Backend,
    receipt_id: &str,
    txn: &GraphTxnState,
    graph: &str,
) -> Result<Option<MutationBatchRecord>, String> {
    let key = |namespace: &str| {
        medulla_server_api::batch_compile::opaque_coordinator_key(namespace, graph, receipt_id)
    };
    let ids = match txn.is_multi_graph() {
        true => vec![child_batch_id(receipt_id, graph)],
        false => vec![key("txn"), key("crossmodal")],
    };
    let fname = medulla_kernel::persist::sanitize(graph);
    for id in ids {
        let record = backend.read_mutation_batch(&fname, &id).await?;
        if let Some(record) = record.filter(|of| of.status == MutationBatchStatus::Committed) {
            return Ok(Some(record));
        }
    }
    Ok(None)
}

/// Finish the sealed transaction of `record`. `Ok` says that its receipt has ended.
pub async fn finish(
    state: &Arc<RwLock<ServerState>>,
    record: &MutationBatchRecord,
) -> Result<(), String> {
    let receipt_id = record.batch.batch_id.as_str();
    let _lock = medulla_server_mutation::mutation_batch::lock_txn_coordinator(receipt_id).await;
    let backend = stored(state).await?;
    let Some(open) = open_saga(&backend, record)? else {
        return Ok(());
    };
    let caller = sealed_caller(&backend, record)?;
    let context = caller.context(&state.read().await.context, receipt_id);
    let authority = CarrierAuthority::from_verified(&context)?;
    let work = async {
        let (_, txn) = resume_txn_staging(
            backend.as_redb().ok_or_else(no_store)?,
            &open,
            authority.actor_scope(),
            Some(authority.tenant_scope()),
        )?;
        let txn = txn.ok_or_else(|| "the receipt holds no sealed plan".to_string())?;
        let receipt = TxnReceipt {
            backend: Arc::clone(&backend),
            saga: open,
        };
        let _open =
            medulla_server_api::api::reentry::open_graphs(state, txn.touched_graphs()).await?;
        if txn.is_multi_graph() {
            let agent = Some(caller.agent.as_str());
            let nonce = authority.attempt_nonce();
            let response = commit_prepared(state, 0, agent, txn, receipt, nonce).await;
            if let Some(refusal) = response.refusal_text() {
                return Err(refusal);
            }
        } else {
            end_with_its_graph(state, &backend, &txn, receipt).await?;
        }
        cleanup_cross_shard_decision(state, receipt_id).await
    };
    finish_admitted_write(saga::scope_admin_saga_authority(authority.clone(), work)).await
}

/// The graph has the commit and only the receipt is missing: end it with the result of the graph.
/// The rows in memory follow the store.
async fn end_with_its_graph(
    state: &Arc<RwLock<ServerState>>,
    backend: &Backend,
    txn: &GraphTxnState,
    receipt: TxnReceipt,
) -> Result<(), String> {
    let receipt_id = receipt_coordinator_id(&receipt);
    let part = committed_part(backend, &receipt_id, txn, &txn.graph)
        .await?
        .ok_or_else(|| "the graph has no part of the transaction".to_string())?;
    let bytes = part
        .result_msgpack
        .as_deref()
        .ok_or_else(|| "committed transaction has no durable result".to_string())?;
    let result = decode_txn_result(bytes)?;
    let core = state
        .read()
        .await
        .registry
        .get(&txn.graph)
        .map(|entry| entry.core.clone());
    if let Some(core) = core {
        let _graph =
            medulla_server_api_knob_config::routed_write_coalescer::lock_graph(&txn.graph).await;
        let (snapshot, version) = backend
            .read_authoritative_graph_snapshot(&medulla_kernel::persist::sanitize(&txn.graph))
            .await?
            .ok_or_else(|| "committed transaction graph image is missing".to_string())?;
        core.install_committed_snapshot(snapshot, version)?;
    }
    finish_txn_receipt(receipt, result).map(|_| ())
}

/// End the sealed transaction of `record`, which the engine does not finish. Answers the refusal
/// that every repeat gets; it names the graphs that have the commit and those that have not.
pub async fn give_up(
    state: &Arc<RwLock<ServerState>>,
    record: &MutationBatchRecord,
    cause: &str,
) -> Result<String, String> {
    let receipt_id = record.batch.batch_id.as_str();
    let _lock = medulla_server_mutation::mutation_batch::lock_txn_coordinator(receipt_id).await;
    let backend = stored(state).await?;
    let Some(open) = open_saga(&backend, record)? else {
        return Ok(String::new());
    };
    let refusal = progress(&backend, record).await?.refusal(cause);
    let redb = backend.as_redb().ok_or_else(no_store)?;
    let end = saga::given_up_result(&refusal);
    saga::finish_admin_saga(redb, open.batch, open.created_at_ms, end)?;
    Ok(refusal)
}

async fn stored(state: &Arc<RwLock<ServerState>>) -> Result<Backend, String> {
    state.read().await.persistence.clone().ok_or_else(no_store)
}

fn no_store() -> String {
    "a sealed transaction requires durable redb".to_string()
}

/// The receipt of `record` when it is still open.
fn open_saga(
    backend: &Backend,
    record: &MutationBatchRecord,
) -> Result<Option<saga::AdminSaga>, String> {
    let redb = backend.as_redb().ok_or_else(no_store)?;
    let actor = Some(record.committing_actor()?);
    let open = saga::resume_named_admin_saga(redb, &record.batch.batch_id, actor)?;
    Ok(open.filter(|open| open.prepared))
}
