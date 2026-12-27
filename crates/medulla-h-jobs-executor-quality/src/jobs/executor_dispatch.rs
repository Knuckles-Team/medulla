//! Private implementation module for the analytics job handler: the `Dispatch` claim
//! (MEDULLA-PLACEMENT-R790.2).
//!
//! A dispatch job carries one engine-internal [`Method`] as nested MessagePack. The one job
//! runner mints the job's context from its authority record with
//! [`VerifiedRequestContext::acting_for_job`] and dispatches the method through
//! [`dispatch_verified_request`]: the method runs under the originator's own verified
//! authority, so its row access is the originator's, gated at dispatch — never under a
//! standing service identity.
//!
//! A housekeeping job carries the `housekeeping` marker instead of an originator record
//! (MEDULLA-PLACEMENT-R790.2): it runs as the engine maintenance principal
//! (MEDULLA-IDENTITY-R760.3) carrying the maintenance grant catalogue
//! ([`MAINTENANCE_SCOPES`], MEDULLA-PLACEMENT-R790.3) — the coarse KG pair and
//! nothing else, with the row rule and the store boundaries as the real boundary.

use medulla_jobs::model::Checkpoint;
use medulla_jobs::store::JobStore;
use medulla_jobs::{ResultColumn, TypedJobResult};

use super::*;
use medulla_protocol_types::protocol::{Method, Request};
use medulla_server_api::api::reentry::dispatch_verified_request;
use medulla_server_api::state::ServerState;
use medulla_server_api_knob_config::authority_context::VerifiedRequestContext;

/// The runner identity recorded as the acting host of every dispatch context.
const JOB_RUNNER: &str = "engine:job-runner";

/// The verified target of one dispatch claim: the graph the method runs against and the
/// method itself, as nested MessagePack.
pub(super) struct DispatchTarget {
    pub graph: String,
    pub method_msgpack: Vec<u8>,
}

pub(super) async fn execute_dispatch_claim(
    state: &Arc<RwLock<ServerState>>,
    store: &Arc<JobStore>,
    job: &medulla_jobs::AnalyticsJob,
    worker_ref: &str,
    epoch: u64,
    target: DispatchTarget,
) -> Result<(), String> {
    store
        .checkpoint_fenced(
            &job.job_id,
            worker_ref,
            epoch,
            Checkpoint {
                progress: 0.1,
                label: "dispatching".to_string(),
                state_blob: None,
                updated_at_ms: unix_ms(),
            },
            unix_ms(),
        )
        .map_err(|error| error.to_string())?;
    let method: Method = rmp_serde::from_slice(&target.method_msgpack)
        .map_err(|_| "dispatch method decoding failed".to_string())?;
    // The authority the method is dispatched under: the job's own record, or — for a
    // housekeeping job — the engine maintenance principal carrying the maintenance grant
    // catalogue (MEDULLA-PLACEMENT-R790.3): the coarse KG pair, with the row rule and the
    // store boundaries as the real boundary.
    let authority = job
        .policy
        .authority
        .clone()
        .unwrap_or_else(|| medulla_jobs::JobAuthority {
            originator: medulla_isolation::isolation::maintenance::MAINTENANCE_AGENT.to_string(),
            tenant: job.policy.tenant.clone(),
            scopes: medulla_isolation::isolation::maintenance::MAINTENANCE_SCOPES
                .iter()
                .map(|scope| (*scope).to_string())
                .collect(),
            delegation: Vec::new(),
            run: None,
        });
    let context = VerifiedRequestContext::acting_for_job(&authority, JOB_RUNNER);
    let response = dispatch_verified_request(
        state,
        Request {
            id: 0,
            graph: target.graph.clone(),
            auth_token: String::new(),
            agent_id: Some(context.agent_id().to_string()),
            method,
            trace_id: None,
        },
        context,
    )
    .await;
    if response.error.is_some() {
        // The dispatched method refused or failed under the job's authority: the attempt
        // ends under the runner's execution code, never as an identity verdict — the
        // identity verdicts belong to the gate, which already ran.
        tracing::warn!(
            job_id = %job.job_id,
            error = response.refusal_text(),
            "analytics job attempt failed: the dispatched method was refused"
        );
        let _ = fail_attempt(
            store,
            &job.job_id,
            worker_ref,
            epoch,
            "worker_execution_failed",
            unix_ms(),
        );
        return Ok(());
    }
    let now = unix_ms();
    store
        .checkpoint_fenced(
            &job.job_id,
            worker_ref,
            epoch,
            Checkpoint {
                progress: 0.9,
                label: "dispatched".to_string(),
                state_blob: None,
                updated_at_ms: now,
            },
            now,
        )
        .map_err(|error| error.to_string())?;
    // The dispatch's effect IS the job's result: the method ran under the job's authority.
    // The staged result carries no rows of its own — only the lineage the publication
    // commits (claim, evidence, activity and dataset nodes) needs.
    let schema: Vec<ResultColumn> = [
        ("id", "string", false),
        ("kind", "string", false),
        ("confidence", "float64", false),
        ("evidence_refs", "list<string>", false),
        ("source_refs", "list<string>", false),
        ("proof_ids", "list<string>", false),
        ("contradiction_ids", "list<string>", false),
    ]
    .iter()
    .map(|(name, logical_type, nullable)| ResultColumn {
        name: (*name).to_string(),
        logical_type: (*logical_type).to_string(),
        nullable: *nullable,
    })
    .collect();
    let result = TypedJobResult::new(
        schema,
        Vec::new(),
        vec![job.input_snapshot.dataset_ref.clone()],
        Vec::new(),
        None,
        None,
        reproducibility_manifest(&job.input_snapshot, &job.algo, &job.policy),
    )?;
    let staged = store
        .stage_result_fenced(&job.job_id, worker_ref, epoch, result, unix_ms())
        .map_err(|error| error.to_string())?;
    publish_staged_result(state, store, staged, worker_ref, epoch).await
}
