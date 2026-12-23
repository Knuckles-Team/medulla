//! Private transaction commit_core implementation.

use super::*;

/// The declared `Commit` result for a successful commit's boolean outcome.
/// `keyed_replay` is `None` for a commit without a caller idempotency key, else whether
/// this answer replayed an earlier commit under that key.
pub(super) fn commit_outcome(
    result: Option<ResultPayload>,
    keyed_replay: Option<bool>,
) -> Result<ResultPayload, String> {
    let Some(ResultPayload::Bool(committed)) = result else {
        return Err("transaction commit answered a non-boolean outcome".to_string());
    };
    let outcome = match keyed_replay {
        Some(replayed) => {
            medulla_protocol_types_result_contract::result_contract::transactions::CommitOutcome::Keyed {
                committed,
                replayed,
            }
        }
        None => {
            medulla_protocol_types_result_contract::result_contract::transactions::CommitOutcome::Unkeyed(committed)
        }
    };
    ResultPayload::of::<medulla_protocol_types_result_contract::result_contract::transactions::Commit>(
        outcome,
    )
}

#[cfg(test)]
pub(super) async fn commit(
    state: &Arc<RwLock<ServerState>>,
    req_id: u64,
    caller: Option<&str>,
    txn_id: &str,
    idempotency_key: Option<&str>,
    attempt_nonce: Option<Nonce>,
    tenant_scope: Option<&str>,
) -> Response {
    commit_with_owner(
        state,
        CommitRequest {
            req_id,
            caller,
            txn_id,
            idempotency_key,
            attempt_nonce,
            tenant_scope,
            owner_scope: None,
        },
    )
    .await
}

/// One `Commit` request as the transaction handler received it: the wire request
/// id, the authenticated caller, the transaction and its optional idempotency key,
/// the retry nonce, and the verified tenant/owner scopes it must stay inside.
pub(super) struct CommitRequest<'a> {
    pub(super) req_id: u64,
    pub(super) caller: Option<&'a str>,
    pub(super) txn_id: &'a str,
    pub(super) idempotency_key: Option<&'a str>,
    pub(super) attempt_nonce: Option<Nonce>,
    pub(super) tenant_scope: Option<&'a str>,
    pub(super) owner_scope: Option<&'a str>,
}

pub(super) async fn commit_with_owner(
    state: &Arc<RwLock<ServerState>>,
    request: CommitRequest<'_>,
) -> Response {
    let CommitRequest {
        req_id,
        caller,
        txn_id,
        idempotency_key,
        attempt_nonce,
        tenant_scope,
        owner_scope,
    } = request;
    if consensus_apply_is_authorized() {
        return Response::err(
            req_id,
            "clustered Commit requires the typed participant protocol",
        );
    }
    let keyed = idempotency_key.is_some();
    // Serialize every first attempt/retry for this opaque parent.  This also closes
    // the restart race where two callers simultaneously discover the same Prepared
    // plan and try to resume its remaining children.
    let parent_id = commit_receipt_id(txn_id, idempotency_key, tenant_scope);
    let _coordinator_guard =
        medulla_server_mutation::mutation_batch::lock_txn_coordinator(&parent_id).await;

    // An open transaction keeps its graphs in memory by its name in `open_txns`; from here on the
    // commit holds them. A graph that can not be opened refuses while the transaction is open.
    let touched = {
        let s = state.read().await;
        s.open_txns
            .get(txn_id)
            .map(|txn| txn.lock().touched_graphs())
            .unwrap_or_default()
    };
    let mut open_cores = match medulla_server_api::api::reentry::open_graphs(state, touched).await {
        Ok(cores) => cores,
        Err(refusal) => return Response::err(req_id, refusal),
    };
    let (open, persistence, open_map) = {
        let s = state.read().await;
        (
            s.open_txns.remove(txn_id),
            s.persistence.clone(),
            s.open_txns.clone(),
        )
    };
    let resumed = open.is_none();
    let (mut txn, receipt) = match open {
        Some((_id, txn_mutex)) => {
            match commit_open_txn(
                state,
                CommitOpenTxnArgs {
                    req_id,
                    caller,
                    txn_id,
                    idempotency_key,
                    tenant_scope,
                    owner_scope,
                    keyed,
                    txn_mutex,
                    persistence,
                    open_map,
                    attempt_nonce,
                },
            )
            .await
            {
                Ok(pair) => pair,
                Err(response) => return response,
            }
        }
        None => match commit_resume_txn(
            state,
            ResumeTxnRequest {
                req_id,
                caller,
                receipt_key: CommitReceiptKey {
                    txn_id,
                    idempotency_key,
                    expected_tenant: tenant_scope,
                },
                persistence,
                attempt_nonce,
            },
            keyed,
        )
        .await
        {
            Ok(pair) => pair,
            Err(response) => return response,
        },
    };

    // A transaction resumed from its receipt was not open above, and one that was open may have
    // staged a write to another graph since. The receipt stays prepared when a graph can not be
    // opened, so the caller may retry.
    let mut missing = txn.touched_graphs();
    missing.retain(|graph| !open_cores.iter().any(|(name, _)| name == graph));
    if !missing.is_empty() {
        match medulla_server_api::api::reentry::open_graphs(state, missing).await {
            Ok(cores) => open_cores.extend(cores),
            Err(refusal) => return Response::err(req_id, refusal),
        }
    }
    // A plan sealed by an earlier version may name rows its caller cannot read.
    if resumed {
        if let Err(error) = super::receipts::bind_txn_rows(state, caller, &mut txn).await {
            return Response::err(req_id, error);
        }
    }
    let replaced = txn.replaced.clone();
    let mut response = commit_prepared(state, req_id, caller, txn, receipt, attempt_nonce).await;
    drop(open_cores);
    response.error = response.error.map(|text| replaced.restore(&text));
    response.error_detail = response.error_detail.map(|text| replaced.restore(&text));
    tag_commit_response(
        response,
        CommitResponseOptions {
            replayed: false,
            keyed,
        },
    )
}

/// Arguments for [`commit_open_txn`], grouped so the split-out helper keeps a
/// readable arity (clippy::too_many_arguments).
pub(super) struct CommitOpenTxnArgs<'a> {
    pub(super) req_id: u64,
    pub(super) caller: Option<&'a str>,
    pub(super) txn_id: &'a str,
    pub(super) idempotency_key: Option<&'a str>,
    pub(super) tenant_scope: Option<&'a str>,
    pub(super) owner_scope: Option<&'a str>,
    pub(super) keyed: bool,
    pub(super) txn_mutex: parking_lot::Mutex<GraphTxnState>,
    pub(super) persistence:
        Option<Arc<dyn medulla_server_api::api::persistence::PersistenceBackend>>,
    pub(super) open_map: Arc<dashmap::DashMap<String, parking_lot::Mutex<GraphTxnState>>>,
    pub(super) attempt_nonce: Option<Nonce>,
}

/// The `commit`-time path for a txn still open in RAM: authorize the staged
/// plan, atomically seal it as Prepared (or return its replay), and hand the
/// staged state + receipt back to the caller. `Err(_)` carries the final,
/// already `tag_commit_response`-tagged `Response` for an early return.
// Err carries the protocol Response verbatim; boxing ripples through callers (precedent: medulla-h-compute).
#[allow(clippy::result_large_err)]
pub(super) async fn commit_open_txn(
    state: &Arc<RwLock<ServerState>>,
    args: CommitOpenTxnArgs<'_>,
) -> Result<(GraphTxnState, TxnReceipt), Response> {
    let CommitOpenTxnArgs {
        req_id,
        caller,
        txn_id,
        idempotency_key,
        tenant_scope,
        owner_scope,
        keyed,
        txn_mutex,
        persistence,
        open_map,
        attempt_nonce,
    } = args;
    let mut txn = txn_mutex.into_inner();
    // Until parent preparation succeeds, preserve the historical retry contract:
    // an encryption/configuration/fsync error puts staging back in RAM.  Once the
    // atomic Prepared+encrypted-plan commit returns, the durable plan becomes the
    // sole mutable authority and the transaction is frozen.
    let mut restore = TxnRestoreGuard::new(open_map, txn_id, txn.clone());
    let owner_check = owner_scope
        .map(|owner| validate_txn_owner_scope(&txn, tenant_scope, owner))
        .unwrap_or_else(|| validate_txn_owner(&txn, tenant_scope, caller.unwrap_or_default()));
    owner_check.map_err(|error| Response::err(req_id, error))?;
    if txn.is_multi_graph() && txn.is_cross_modal() {
        return Err(Response::err(
            req_id,
            "INVALID_ARGUMENT: a transaction over several graphs writes only nodes and edges; it \
             cannot carry vectors, blob references, measurements, axioms, constructs or plan \
             results; use one transaction for each graph",
        ));
    }
    // Before the plan is sealed, so every route that commits it finds the owners in it.
    if let Err(error) = super::receipts::bind_txn_rows(state, caller, &mut txn).await {
        return Err(Response::err(req_id, error));
    }
    if let Err(error) = authorize_txn_plan(state, caller, &txn).await {
        return Err(Response::err(req_id, txn.replaced.restore(&error)));
    }
    // B-9: `begin_txn_receipt` resolves the receipt's identity via
    // `commit_receipt_id` -- keyed by `idempotency_key` when the caller
    // supplied one (so THIS retry, even under a freshly re-staged `txn_id`,
    // lands on the SAME durable receipt row as a prior attempt that used the
    // same key), or by `txn_id` alone exactly as before when it did not.
    let (receipt, replayed) = match begin_txn_receipt(
        persistence.clone(),
        req_id,
        caller,
        txn_id,
        &txn,
        idempotency_key,
        attempt_nonce,
    ) {
        Ok(value) => value,
        Err(error) => return Err(Response::err(req_id, error)),
    };
    restore.complete();
    if let Some(result) = replayed {
        let parent_id = commit_receipt_id(txn_id, idempotency_key, Some(txn.tenant_scope.as_str()));
        if let Err(error) = cleanup_cross_shard_decision(state, &parent_id).await {
            return Err(Response::err(
                req_id,
                format!("transaction cleanup failed: {error}"),
            ));
        }
        return Err(tag_commit_response(
            Response::ok(req_id, result),
            CommitResponseOptions {
                replayed: true,
                keyed,
            },
        ));
    }
    Ok((txn, receipt))
}

/// The `commit`-time path when no matching txn is open in RAM: reconcile a
/// crash-recovered commit, or resume a durably Prepared parent. `Err(_)`
/// carries the final, already `tag_commit_response`-tagged `Response` for an
/// early return.
// Err carries the protocol Response verbatim; boxing ripples through callers (precedent: medulla-h-compute).
#[allow(clippy::result_large_err)]
pub(super) async fn commit_resume_txn(
    state: &Arc<RwLock<ServerState>>,
    request: ResumeTxnRequest<'_>,
    keyed: bool,
) -> Result<(GraphTxnState, TxnReceipt), Response> {
    let req_id = request.req_id;
    let key = &request.receipt_key;
    let parent_id = commit_receipt_id(key.txn_id, key.idempotency_key, key.expected_tenant);
    match reconcile_or_resume_txn(state, request).await? {
        ResumedCommit::Replayed(response) => {
            if let Err(error) = cleanup_cross_shard_decision(state, &parent_id).await {
                return Err(Response::err(
                    req_id,
                    format!("transaction cleanup failed: {error}"),
                ));
            }
            Err(tag_commit_response(
                *response,
                CommitResponseOptions {
                    replayed: true,
                    keyed,
                },
            ))
        }
        ResumedCommit::Prepared(prepared) => Ok(*prepared),
    }
}

/// A `Commit` (or consensus prepare) that found no matching txn open in RAM,
/// addressed by its durable receipt key.
pub(super) struct ResumeTxnRequest<'a> {
    pub(super) req_id: u64,
    pub(super) caller: Option<&'a str>,
    pub(super) receipt_key: CommitReceiptKey<'a>,
    pub(super) persistence:
        Option<Arc<dyn medulla_server_api::api::persistence::PersistenceBackend>>,
    pub(super) attempt_nonce: Option<Nonce>,
}

/// What the durable receipt says about a transaction that is not open in RAM.
pub(super) enum ResumedCommit {
    /// The commit already reached its terminal answer; the caller tags (and, on
    /// the ordinary path, cleans up after) this untagged response.
    Replayed(Box<Response>),
    /// A durably Prepared parent and its recovered plan, still to be finished.
    /// Boxed: the transaction state dwarfs a replayed response.
    Prepared(Box<(GraphTxnState, TxnReceipt)>),
}

/// Reconcile a crash-recovered commit, or resume a durably Prepared parent.
/// Shared by the ordinary `Commit` path and the consensus prepare path, which
/// differ only in what they do with the outcome. `Err(_)` is a final response.
// Err carries the protocol Response verbatim; boxing ripples through callers (precedent: medulla-h-compute).
#[allow(clippy::result_large_err)]
pub(super) async fn reconcile_or_resume_txn(
    state: &Arc<RwLock<ServerState>>,
    request: ResumeTxnRequest<'_>,
) -> Result<ResumedCommit, Response> {
    let ResumeTxnRequest {
        req_id,
        caller,
        receipt_key:
            CommitReceiptKey {
                txn_id,
                idempotency_key,
                expected_tenant,
            },
        persistence,
        attempt_nonce,
    } = request;
    match reconcile_committed_txn(
        state,
        req_id,
        caller,
        txn_id,
        idempotency_key,
        expected_tenant,
        attempt_nonce,
    )
    .await
    {
        Ok(Some(response)) => return Ok(ResumedCommit::Replayed(Box::new(response))),
        Ok(None) => {}
        Err(error) => {
            return Err(Response::err(req_id, error));
        }
    }
    let resumed = resume_txn_receipt(
        persistence,
        req_id,
        caller,
        txn_id,
        idempotency_key,
        expected_tenant,
        attempt_nonce,
    )
    .map_err(|error| Response::err(req_id, error))?;
    let Some((receipt, replayed, recovered)) = resumed else {
        return Err(Response::err(req_id, TRANSACTION_NOT_OF_CALLER));
    };
    if let Some(result) = replayed {
        return Ok(ResumedCommit::Replayed(Box::new(Response::ok(
            req_id, result,
        ))));
    }
    let Some(txn) = recovered else {
        return Err(Response::err(
            req_id,
            "prepared transaction has no recovery plan",
        ));
    };
    Ok(ResumedCommit::Prepared(Box::new((txn, receipt))))
}
