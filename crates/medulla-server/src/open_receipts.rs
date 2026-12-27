//! The engine finishes the commits that nobody saw end (MEDULLA-DURABLE-KERNEL-R034.2).
//!
//! One request can write several graphs or stores, one after the other. Its plan is sealed before
//! the first part, and its rights are judged then. When the process stops between two parts, or a
//! part is refused, some of them have the write and some have not. The engine then finishes exactly
//! the sealed plan for the caller it was admitted for: at its start before any listener opens, and
//! in a sweep while it runs. The caller needs to do nothing; a repeat gets the same answer.
//!
//! The states are those of `SEALED_WRITE_MACHINE`. A write belongs to the worker that holds the
//! lane of its receipt. Each attempt is recorded in the audit log before it begins, so an attempt
//! that ends the process counts too. After the configured number of attempts the write is refused
//! for good: its receipt says which parts are written, and `AuditList` lists it under
//! `receipt.refused`.
//!
//! A write that is stored nowhere is left to its caller, who may have been told a refusal and have
//! sent another write since. It ends after `receipt.keep_unwritten_secs`.

use std::sync::Arc;
use std::time::Duration;

#[cfg(feature = "decide")]
use medulla_h_decide_commit::decide::knowledge_curation::open_plan::{self, OpenPlan};
use medulla_h_txn::txn::finish_sealed as transaction;
use medulla_persistence::redb_backend::{AttemptRecord, RedbBackend, SealedWriteAudit};
use medulla_persistence::AsRedb;
use medulla_protocol_types::mutation_batch::MutationBatchRecord;
use medulla_server_api::api::persistence::PersistenceBackend;
use medulla_server_api::sealed_write::{SealedCaller, SealedKind, SealedProgress};
use medulla_server_api::state::ServerState;
use medulla_server_api_knob_config::carrier::CarrierAuthority;
use medulla_server_api_knob_config::knob_config::knobs;
use medulla_server_graph_served_methods::dispatch::sparql_update::finish_sealed as sparql_update;
use medulla_server_ops::api::query_txn::txn_intent::{self, CommitIntent};
use medulla_types_contract::sealed_write_machine::{SealedWriteEvent, SealedWriteState};
use tokio::sync::RwLock;

type State = Arc<RwLock<ServerState>>;
type Backend = Arc<dyn PersistenceBackend>;

/// Finish every open write before the engine answers its first request. Each one is tried until it
/// has ended; one that can not be finished is refused and stops neither the start nor the others.
pub async fn finish_at_start(state: &State) {
    pass(state, true).await;
}

/// One sweep of the running engine: one attempt for each open write.
pub async fn tick(state: State) {
    pass(&state, false).await;
}

/// A write that was admitted and has not ended.
#[derive(Clone)]
enum Open {
    Transaction(Box<MutationBatchRecord>),
    SparqlUpdate(Box<MutationBatchRecord>),
    Sql(Box<CommitIntent>),
    #[cfg(feature = "decide")]
    Curation(Box<OpenPlan>),
}

async fn pass(state: &State, to_the_end: bool) {
    // The participants of a cluster finish their transactions by its own protocol.
    if clustered() {
        return;
    }
    let (backend, persist_dir) = {
        let current = state.read().await;
        (current.persistence.clone(), current.persist_dir.clone())
    };
    let Some(backend) = backend.filter(|backend| backend.as_redb().is_some()) else {
        return;
    };
    let mut after = String::new();
    loop {
        let page = match page_of_receipts(&backend, &after) {
            Ok(page) => page,
            Err(error) => {
                tracing::error!(error = %error, "the open receipts can not be read");
                break;
            }
        };
        let Some(last) = page.last() else { break };
        after = last.batch.batch_id.clone();
        for record in page {
            if transaction::is_transaction(&record) {
                settle(
                    state,
                    &backend,
                    Open::Transaction(Box::new(record)),
                    to_the_end,
                )
                .await;
            } else if sparql_update::is_update(&record) {
                settle(
                    state,
                    &backend,
                    Open::SparqlUpdate(Box::new(record)),
                    to_the_end,
                )
                .await;
            }
        }
    }
    if let Some(dir) = persist_dir {
        let (intents, unread) = txn_intent::list_open(std::path::Path::new(&dir));
        if unread > 0 {
            tracing::error!(
                unread,
                "commit intents can not be read; they stay for the next sweep"
            );
        }
        for intent in intents {
            settle(state, &backend, Open::Sql(Box::new(intent)), to_the_end).await;
        }
    }
    #[cfg(feature = "decide")]
    finish_curation_plans(state, &backend, to_the_end).await;
}

fn page_of_receipts(backend: &Backend, after: &str) -> Result<Vec<MutationBatchRecord>, String> {
    let redb = redb_of(backend)?;
    let limit = knobs().receipt_page as usize;
    medulla_transaction::read_open_sealed(&redb.admin_mutations_read()?, after, limit)
}

#[cfg(feature = "decide")]
async fn finish_curation_plans(state: &State, backend: &Backend, to_the_end: bool) {
    let has_store = state
        .read()
        .await
        .persist_dir
        .as_deref()
        .is_some_and(|dir| {
            std::path::Path::new(dir)
                .join(open_plan::STORE_FILE)
                .exists()
        });
    if !has_store {
        return;
    }
    match open_plan::list(state, knobs().receipt_page as usize).await {
        Ok(plans) => {
            for plan in plans {
                settle(state, backend, Open::Curation(Box::new(plan)), to_the_end).await;
            }
        }
        Err(error) => tracing::error!(error = %error, "the open curation plans can not be read"),
    }
}

fn redb_of(backend: &Backend) -> Result<&RedbBackend, String> {
    backend
        .as_redb()
        .ok_or_else(|| "the store of receipts is not available".to_string())
}

fn clustered() -> bool {
    #[cfg(feature = "raft")]
    {
        !matches!(
            medulla_raft::raft::config::RaftClusterConfig::from_env(),
            Ok(None)
        )
    }
    #[cfg(not(feature = "raft"))]
    {
        false
    }
}

/// Bring one open write one step, or `to_the_end`, further.
async fn settle(state: &State, backend: &Backend, open: Open, to_the_end: bool) {
    let caller = match open.caller(backend) {
        Ok(caller) => caller,
        // The key of the seals may be missing in this start: the write stays for the next one.
        Err(error) => {
            tracing::error!(receipt = %open.id(), error = %error, "an open commit can not be opened");
            return;
        }
    };
    let receipt_id = open.id();
    let audit = SealedWriteAudit {
        tenant: &caller.tenant,
        principal: &caller.principal,
        kind: open.kind().name(),
        receipt_id: &receipt_id,
        sealed_at_ms: open.sealed_at_ms(),
    };
    if let Err(error) = advance(state, backend, &open, &audit, to_the_end).await {
        tracing::error!(receipt = %receipt_id, error = %error, "an open commit was not finished");
    }
}

async fn advance(
    state: &State,
    backend: &Backend,
    open: &Open,
    audit: &SealedWriteAudit<'_>,
    to_the_end: bool,
) -> Result<(), String> {
    let redb = redb_of(backend)?;
    let age_ms = medulla_server_api::txn::now_ms().saturating_sub(audit.sealed_at_ms);
    // The request that sealed a young write may still be at work on it.
    if !to_the_end && age_ms < knobs().receipt_sweep_secs.saturating_mul(1_000) {
        return Ok(());
    }
    if open.progress(state, backend).await?.written.is_empty() {
        let kept_ms = knobs().receipt_keep_unwritten_secs.saturating_mul(1_000);
        if age_ms < kept_ms {
            return Ok(());
        }
        let machine = SealedWriteState::Sealed
            .apply(SealedWriteEvent::Take, true)
            .and_then(|running| running.after_failure(false))
            .map_err(|refused| refused.to_string())?;
        debug_assert_eq!(machine, SealedWriteState::Refused);
        return give_up(state, redb, open, audit, "nobody repeated it in time").await;
    }
    let mut cause = "the process ended in the last attempt".to_string();
    for attempt in 1..=knobs().receipt_attempts {
        if redb.audit_attempt(audit, attempt).await? == AttemptRecord::Spent {
            continue;
        }
        let running = SealedWriteState::Sealed
            .apply(SealedWriteEvent::Take, true)
            .map_err(|refused| refused.to_string())?;
        let answer = attempt_once(state, open).await;
        redb.audit_attempt_end(audit, attempt, answer.is_ok())
            .await?;
        let Err(error) = answer else {
            tracing::info!(
                kind = audit.kind,
                "the engine finished a commit for its caller"
            );
            return Ok(());
        };
        tracing::warn!(kind = audit.kind, attempt, error = %error, "a commit is not finished yet");
        cause = error;
        let next = running
            .after_failure(attempt < knobs().receipt_attempts)
            .map_err(|refused| refused.to_string())?;
        if next == SealedWriteState::Sealed && !to_the_end {
            return Ok(());
        }
    }
    give_up(state, redb, open, audit, &cause).await
}

/// One attempt, in a task of its own: a panic or an attempt that takes too long is a failed one.
async fn attempt_once(state: &State, open: &Open) -> Result<(), String> {
    let (state, open) = (Arc::clone(state), open.clone());
    let work = async move { open.finish(&state).await };
    let mut task = tokio::spawn(medulla_server_api::request_scope::engine_work(
        "open receipts",
        work,
    ));
    match tokio::time::timeout(Duration::from_secs(knobs().receipt_attempt_secs), &mut task).await {
        Ok(Ok(answer)) => answer,
        Ok(Err(_)) => Err("INTERNAL: the attempt broke off".to_string()),
        Err(_) => {
            task.abort();
            Err("DEADLINE_EXCEEDED: the attempt took too long".to_string())
        }
    }
}

async fn give_up(
    state: &State,
    redb: &RedbBackend,
    open: &Open,
    audit: &SealedWriteAudit<'_>,
    cause: &str,
) -> Result<(), String> {
    let refusal = open.give_up(state, cause).await?;
    redb.audit_given_up(audit).await?;
    tracing::error!(kind = audit.kind, refusal = %refusal, "the engine gave a commit up");
    Ok(())
}

impl Open {
    fn id(&self) -> String {
        match self {
            Self::Transaction(record) | Self::SparqlUpdate(record) => record.batch.batch_id.clone(),
            Self::Sql(intent) => intent.operation_id().simple().to_string(),
            #[cfg(feature = "decide")]
            Self::Curation(plan) => format!("curation:{}:{}", plan.caller.tenant, plan.proposal_id),
        }
    }

    fn kind(&self) -> SealedKind {
        match self {
            Self::Transaction(_) => SealedKind::Transaction,
            Self::SparqlUpdate(_) => SealedKind::SparqlUpdate,
            Self::Sql(_) => SealedKind::SqlTransaction,
            #[cfg(feature = "decide")]
            Self::Curation(_) => SealedKind::CurationProposal,
        }
    }

    fn sealed_at_ms(&self) -> u64 {
        match self {
            Self::Transaction(record) | Self::SparqlUpdate(record) => record.committed_at_ms,
            Self::Sql(intent) => intent.created_at_ms,
            #[cfg(feature = "decide")]
            Self::Curation(plan) => plan.sealed_at_ms,
        }
    }

    fn caller(&self, backend: &Backend) -> Result<SealedCaller, String> {
        match self {
            Self::Transaction(record) => transaction::sealed_caller(backend, record),
            Self::SparqlUpdate(record) => sparql_update::sealed_caller(redb_of(backend)?, record),
            Self::Sql(intent) => intent
                .caller()
                .cloned()
                .ok_or_else(|| "the commit intent names no caller".to_string()),
            #[cfg(feature = "decide")]
            Self::Curation(plan) => Ok(plan.caller.clone()),
        }
    }

    async fn progress(&self, state: &State, backend: &Backend) -> Result<SealedProgress, String> {
        match self {
            Self::Transaction(record) => transaction::progress(backend, record).await,
            Self::SparqlUpdate(record) => sparql_update::progress(state, record).await,
            // A statement that is refused removes its intent, so one that is there was not
            // answered.
            Self::Sql(intent) => Ok(SealedProgress {
                written: vec!["the commit intent".to_string()],
                missing: vec![intent.graph.clone(), "the user tables".to_string()],
            }),
            #[cfg(feature = "decide")]
            Self::Curation(plan) => Ok(plan.progress()),
        }
    }

    async fn authority_of(
        state: &State,
        intent: &CommitIntent,
    ) -> Result<CarrierAuthority, String> {
        let caller = intent
            .caller()
            .ok_or_else(|| "the commit intent names no caller".to_string())?;
        let id = intent.operation_id().simple().to_string();
        CarrierAuthority::from_verified(&caller.context(&state.read().await.context, &id))
    }

    async fn finish(self, state: &State) -> Result<(), String> {
        match self {
            Self::Transaction(record) => transaction::finish(state, &record).await,
            Self::SparqlUpdate(record) => sparql_update::finish(state, &record).await,
            Self::Sql(intent) => {
                let authority = Self::authority_of(state, &intent).await?;
                medulla_wire_core::wire::finish_commit_intent(state, *intent, authority).await
            }
            #[cfg(feature = "decide")]
            Self::Curation(plan) => {
                medulla_server_router::dispatch::router::finish_curation(state, &plan).await
            }
        }
    }

    /// End the write for good and answer the refusal a repeat gets.
    async fn give_up(&self, state: &State, cause: &str) -> Result<String, String> {
        match self {
            Self::Transaction(record) => transaction::give_up(state, record, cause).await,
            Self::SparqlUpdate(record) => sparql_update::give_up(state, record, cause).await,
            Self::Sql(intent) => {
                let refusal = format!(
                    "TRANSACTION_PARTIALLY_COMMITTED: the engine could not finish the commit over \
                     graph '{}' and the user tables, and one of them can have it ({cause}); read \
                     both; the commit has ended and a repeat answers the same",
                    intent.graph
                );
                let authority = Self::authority_of(state, intent).await?;
                medulla_wire_core::wire::give_up_commit_intent(state, intent, &authority, &refusal)
                    .await?;
                Ok(refusal)
            }
            #[cfg(feature = "decide")]
            Self::Curation(plan) => {
                let refusal = plan.progress().refusal(cause);
                open_plan::refuse(state, plan, &refusal).await?;
                Ok(refusal)
            }
        }
    }
}
