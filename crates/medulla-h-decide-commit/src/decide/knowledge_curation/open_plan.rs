//! The graph write of an admitted curation proposal until it is committed
//! (MEDULLA-DURABLE-KERNEL-R034.2).

use std::sync::{Arc, OnceLock};

use medulla_h_decide_base::decide::planned_write::PlannedWrite;
use medulla_h_decide_base::decide::SharedState;
use medulla_persistence_records::agent_library::{AgentLibraryStateExt, AgentLibraryStore};
use medulla_persistence_records::decision_jobs::{decode_artifact, encode_artifact};
use medulla_protocol_types_result_contract::support_04::ResultPayload;
use medulla_server_api::sealed_write::{SealedCaller, SealedProgress};
use medulla_server_api_knob_config::authority_context::VerifiedRequestContext;
use medulla_server_api_knob_config::carrier::CarrierAuthority;
use medulla_types_contract::contract::Digest256;
use serde::{Deserialize, Serialize};
use tokio::sync::{Mutex, OwnedMutexGuard};

/// The file of the store that holds the plans.
pub const STORE_FILE: &str = medulla_persistence_records::agent_library::AGENT_LIBRARY_FILE;
/// The key prefix of the plans that wait for their graph commit.
const OPEN_PREFIX: &str = "knowledge-open:";
/// The key prefix of the plans the engine gave up.
const REFUSED_PREFIX: &str = "knowledge-refused:";

/// The planned graph write of one proposal and the caller it was admitted for.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct OpenPlan {
    /// The caller.
    pub caller: SealedCaller,
    /// The proposal.
    pub proposal_id: String,
    /// When the plan was stored.
    pub sealed_at_ms: u64,
    node: String,
    graph: String,
    operations: String,
    digest: String,
}

impl OpenPlan {
    pub(super) fn new(
        verified: &VerifiedRequestContext,
        proposal_id: &str,
        node: String,
        graph: &str,
        operations: &[serde_json::Value],
        sealed_at_ms: u64,
    ) -> Result<Self, String> {
        let operations = serde_json::to_string(operations).map_err(|error| error.to_string())?;
        Ok(Self {
            caller: SealedCaller::of(&CarrierAuthority::from_verified(verified)?),
            proposal_id: proposal_id.to_string(),
            sealed_at_ms,
            node,
            graph: graph.to_string(),
            digest: digest_of(graph, &operations)?,
            operations,
        })
    }

    pub(super) fn key(&self) -> String {
        format!("{OPEN_PREFIX}{}", self.proposal_id)
    }

    /// The graph the plan writes.
    pub fn graph(&self) -> &str {
        &self.graph
    }

    /// The node whose presence says that the graph has the plan.
    pub fn node(&self) -> &str {
        &self.node
    }

    /// The planned write, when it is the one that was sealed.
    pub fn planned(&self) -> Result<PlannedWrite, String> {
        if digest_of(&self.graph, &self.operations)? != self.digest {
            return Err("the stored plan of the proposal does not match its digest".to_string());
        }
        Ok(PlannedWrite {
            graph: self.graph.clone(),
            operations: serde_json::from_str(&self.operations)
                .map_err(|_| "the stored plan of the proposal is corrupt".to_string())?,
            reply: ResultPayload::Bool(true),
        })
    }

    /// What is written while the plan is open.
    pub fn progress(&self) -> SealedProgress {
        SealedProgress {
            written: vec!["the decision store".to_string()],
            missing: vec![self.graph.clone()],
        }
    }
}

fn digest_of(graph: &str, operations: &str) -> Result<String, String> {
    let parts = [graph.as_bytes(), operations.as_bytes()];
    Digest256::framed(b"medulla.knowledge_curation.open_plan.v1", &parts)
        .map(|digest| digest.to_hex())
        .map_err(|error| error.to_string())
}

/// The lane of one proposal: its request, a repeat, or the engine that finishes it.
pub async fn lock_proposal(tenant: &str, proposal_id: &str) -> OwnedMutexGuard<()> {
    static LOCKS: OnceLock<Vec<Arc<Mutex<()>>>> = OnceLock::new();
    let key = format!("{tenant}\0{proposal_id}");
    medulla_server_api_knob_config::routed_write_coalescer::striped_lock(&LOCKS, &key).await
}

async fn store_of(state: &SharedState) -> Result<Arc<AgentLibraryStore>, String> {
    state.write().await.ensure_agent_library()
}

/// At most `limit` open plans of all tenants.
pub async fn list(state: &SharedState, limit: usize) -> Result<Vec<OpenPlan>, String> {
    store_of(state)
        .await?
        .decision_artifacts_of_every_tenant(OPEN_PREFIX, limit)?
        .iter()
        .map(|(_, _, bytes)| decode_artifact(bytes, "open curation plan"))
        .collect()
}

/// Whether the plan of the proposal is still open.
pub async fn is_open(state: &SharedState, tenant: &str, proposal_id: &str) -> Result<bool, String> {
    let key = format!("{OPEN_PREFIX}{proposal_id}");
    let row = store_of(state).await?.decision_artifact(tenant, &key)?;
    Ok(row.is_some())
}

/// The graph has the plan of the proposal: it is open no more.
pub async fn close(state: &SharedState, tenant: &str, proposal_id: &str) -> Result<(), String> {
    let store = store_of(state).await?;
    let key = format!("{OPEN_PREFIX}{proposal_id}");
    if store.decision_artifact(tenant, &key)?.is_some() {
        store.remove_decision_artifacts(tenant, &[key], &[])?;
    }
    Ok(())
}

/// The engine gave the plan up. A repeat of the proposal answers `refusal`.
pub async fn refuse(state: &SharedState, open: &OpenPlan, refusal: &str) -> Result<(), String> {
    let tenant = open.caller.tenant.as_str();
    let key = format!("{REFUSED_PREFIX}{}", open.proposal_id);
    let end = encode_artifact(&refusal.to_string())?;
    let store = store_of(state).await?;
    store.put_decision_artifacts_with_state(tenant, &[(key.clone(), end)], &[key])?;
    store.remove_decision_artifacts(tenant, &[open.key()], &[])?;
    Ok(())
}

pub(super) fn refusal_of(
    store: &AgentLibraryStore,
    tenant: &str,
    proposal_id: &str,
) -> Result<Option<String>, String> {
    store
        .decision_artifact(tenant, &format!("{REFUSED_PREFIX}{proposal_id}"))?
        .map(|bytes| decode_artifact(&bytes, "refused curation plan"))
        .transpose()
}
