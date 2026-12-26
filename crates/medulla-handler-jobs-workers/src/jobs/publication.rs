//! Private implementation module for the analytics job handler: the publication
//! closure both planes commit through (MEDULLA-CONTRACT-R076.3). The staged local
//! publish and the routed consensus apply share one write path; the Raft plan
//! types and consensus apply live with the serving plane that owns them.

#[cfg(feature = "program-optimization")]
use medulla_modality::{OpaqueRef, PolicyEnvelope};
#[cfg(feature = "program-optimization")]
use medulla_program::ProgramRevisionIdentity;
use medulla_protocol_contracts::support_04::ResultPayload;
use medulla_protocol_types::protocol::Method;
use medulla_server_api::state::ServerState;

use super::*;

pub fn publication_result(
    claim_id: &str,
    dataset_ref: &str,
    promotion_identity: Option<serde_json::Value>,
) -> ResultPayload {
    let mut result = serde_json::Map::new();
    result.insert(
        "claim_id".to_string(),
        serde_json::Value::String(claim_id.to_string()),
    );
    result.insert(
        "dataset_ref".to_string(),
        serde_json::Value::String(dataset_ref.to_string()),
    );
    if let Some(identity) = promotion_identity {
        result.insert("promotion_identity".to_string(), identity);
    }
    ResultPayload::Json(serde_json::Value::Object(result))
}

/// One analytics publication's durable graph write: where it commits, who it
/// is attributed to, the claimed methods and the result they record.
pub struct PublicationWrite<'a> {
    pub persistence: Option<&'a Arc<dyn medulla_server_api::api::persistence::PersistenceBackend>>,
    pub core: &'a Arc<medulla_graph_core::graph::GraphCore>,
    pub origin: medulla_server_mutation::mutation_batch::CommitOrigin<'a>,
    pub target_graph: &'a str,
    pub batch_id: &'a str,
    pub methods: Vec<Method>,
    pub result: &'a ResultPayload,
    pub attempt_nonce: Option<medulla_method_contract::contract::Nonce>,
    /// The agent the job runs for; every node the write adds is owned by it.
    pub owner: Option<&'a str>,
}

/// Mark every node `methods` adds as owned by `owner`, the agent the job ran for: a node
/// written on a caller's behalf carries that caller's owner, so its row-level rules treat it as
/// the caller's own row.
fn stamp_owner(methods: &mut [Method], owner: &str) -> Result<(), String> {
    for method in methods {
        if let Method::AddNode {
            properties_msgpack, ..
        } = method
        {
            let mut properties = medulla_types::msgpack::decode_property_object(properties_msgpack)
                .map_err(|error| format!("job node properties are not decodable: {error:?}"))?;
            properties
                .entry("_owner".to_string())
                .or_insert_with(|| serde_json::Value::String(owner.to_string()));
            *properties_msgpack =
                rmp_serde::to_vec_named(&properties).map_err(|error| error.to_string())?;
        }
    }
    Ok(())
}

/// Commit a publication as a program promotion when it carries a revision
/// identity, otherwise as an ordinary internal graph write. Both the routed
/// consensus apply and the local staged publication commit through here.
#[cfg(feature = "program-optimization")]
pub async fn commit_promoted_publication(
    mut write: PublicationWrite<'_>,
    promotion: Option<&ProgramRevisionIdentity>,
) -> Result<medulla_protocol_types::mutation_batch::MutationBatchCommit, String> {
    let Some(identity) = promotion else {
        return commit_publication_write(write).await;
    };
    if let Some(owner) = write.owner {
        stamp_owner(&mut write.methods, owner)?;
    }
    medulla_server_mutation::mutation_batch::commit_program_promotion(
        medulla_server_mutation::mutation_batch::ProgramPromotionRequest::new(
            write.persistence,
            write.core,
            write.origin,
            write.target_graph,
            write.batch_id,
            write.methods,
            write.result,
        )
        .with_identity(identity)
        .with_owner(write.owner)
        .with_attempt_nonce(write.attempt_nonce),
    )
    .await
}

/// Commit a publication as an ordinary internal graph write.
pub async fn commit_publication_write(
    mut write: PublicationWrite<'_>,
) -> Result<medulla_protocol_types::mutation_batch::MutationBatchCommit, String> {
    if let Some(owner) = write.owner {
        stamp_owner(&mut write.methods, owner)?;
    }
    medulla_server_mutation::mutation_batch::commit_internal_graph_methods(
        medulla_server_mutation::mutation_batch::InternalGraphCommitRequest::new(
            write.persistence,
            write.core,
            write.origin,
            medulla_server_mutation::mutation_batch::CommitScope {
                tenant: medulla_mutation_types::mutation_scope::RESERVED_SYSTEM_TENANT,
                graph: write.target_graph,
            },
            write.batch_id,
            write.methods,
            write.result,
        )
        .with_attempt_nonce(write.attempt_nonce),
    )
    .await
}

/// Whether the graph already holds the publication of `job`, written in another form: the
/// receipt under `batch_id` was committed for the actor of the job with exactly `result`, and
/// the rows of the job are in the graph.
async fn holds_publication(
    persistence: Option<&Arc<dyn medulla_server_api::api::persistence::PersistenceBackend>>,
    core: &medulla_graph_core::graph::GraphCore,
    graph: &str,
    batch_id: &str,
    job: &medulla_jobs::AnalyticsJob,
    result: &ResultPayload,
) -> Result<bool, String> {
    let Some(persistence) = persistence else {
        return Ok(false);
    };
    let Some(receipt) = persistence
        .read_mutation_batch(&medulla_kernel::persist::sanitize(graph), batch_id)
        .await?
    else {
        return Ok(false);
    };
    let expected = rmp_serde::to_vec_named(result).map_err(|error| error.to_string())?;
    let actor = medulla_server_batch_compile::batch_compile::digest::principal_fingerprint(
        &job.policy.actor,
    )?;
    if receipt.status != medulla_protocol_types::mutation_batch::MutationBatchStatus::Committed
        || receipt.result_msgpack != Some(expected)
        || receipt.committing_actor()? != actor
        || receipt.committing_tenant()?
            != medulla_mutation_types::mutation_scope::RESERVED_SYSTEM_TENANT
    {
        return Ok(false);
    }
    holds_job_rows(core, job)
}

/// Whether every row and relation of the publication of `job` is in `core`. The evidence names
/// its job, tenant, actor and owner, and the dataset names its content.
fn holds_job_rows(
    core: &medulla_graph_core::graph::GraphCore,
    job: &medulla_jobs::AnalyticsJob,
) -> Result<bool, String> {
    let Some(output) = &job.output else {
        return Ok(false);
    };
    let (confidence, calibration) = result_quality(job);
    let plan = medulla_jobs::plan_result_claim(job, confidence, calibration)?;
    let result_ref = job.result_ref();
    let evidence_id = medulla_jobs::claim::evidence_node_id(&result_ref, &job.job_id);
    let dataset_id = medulla_jobs::claim::dataset_node_id(&result_ref);
    for method in &plan.methods {
        let held = match method {
            Method::AddNode { node_id, .. } => {
                let Some(raw) = core
                    .get_node_properties_checked(node_id)
                    .map_err(|error| error.to_string())?
                else {
                    return Ok(false);
                };
                let stored = medulla_types::msgpack::decode_property_object(&raw)
                    .map_err(|error| format!("job node properties are not decodable: {error:?}"))?;
                let text = |key: &str| stored.get(key).and_then(serde_json::Value::as_str);
                if *node_id == evidence_id {
                    text("job_id") == Some(job.job_id.as_str())
                        && text("tenant") == Some(job.policy.tenant.as_str())
                        && text("actor") == Some(job.policy.actor.as_str())
                        && text("_owner") == output.owner_agent.as_deref()
                } else {
                    *node_id != dataset_id
                        || text("content_digest") == Some(output.content_digest.as_str())
                }
            }
            Method::AddEdge {
                source_id,
                target_id,
                ..
            } => core.has_edge(source_id, target_id),
            _ => false,
        };
        if !held {
            return Ok(false);
        }
    }
    Ok(true)
}

pub async fn publish_staged_result(
    state: &Arc<RwLock<ServerState>>,
    store: &JobStore,
    job: medulla_jobs::AnalyticsJob,
    worker_ref: &str,
    epoch: u64,
) -> Result<(), String> {
    let (target_graph, _target_graph_type, core) =
        resolve_core_ref(state, &job.input_snapshot.graph)
            .await
            .ok_or_else(|| "analytics target graph is unavailable".to_string())?;
    let persistence = state.read().await.persistence.clone();
    let (confidence, calibration) = result_quality(&job);
    let plan = medulla_jobs::plan_result_claim(&job, confidence, calibration)?;
    let coordinator = format!("{}\0{}", job.result_ref(), job.job_id);
    let batch_id = medulla_server_batch_compile::batch_compile::digest::opaque_coordinator_key(
        "job-result",
        &target_graph,
        &coordinator,
    );
    let dataset_ref = job
        .output
        .as_ref()
        .map(|output| output.dataset_ref.clone())
        .unwrap_or_default();
    let staged_owner = job
        .output
        .as_ref()
        .and_then(|output| output.owner_agent.clone());
    #[cfg(feature = "program-optimization")]
    let promotion_identity = staged_program_promotion(&job)?;
    #[cfg(feature = "program-optimization")]
    let promotion_value = promotion_identity
        .as_ref()
        .map(serde_json::to_value)
        .transpose()
        .map_err(|error| error.to_string())?;
    let result = publication_result(
        &plan.claim_id,
        &dataset_ref,
        #[cfg(feature = "program-optimization")]
        promotion_value,
        #[cfg(not(feature = "program-optimization"))]
        None,
    );
    let write = PublicationWrite {
        persistence: persistence.as_ref(),
        core: &core,
        origin: medulla_server_mutation::mutation_batch::CommitOrigin {
            request_id: 0,
            principal: Some(&job.policy.actor),
        },
        target_graph: &target_graph,
        batch_id: &batch_id,
        methods: plan.methods,
        result: &result,
        attempt_nonce: None,
        owner: staged_owner.as_deref(),
    };
    #[cfg(feature = "program-optimization")]
    let committed = commit_promoted_publication(write, promotion_identity.as_ref()).await;
    #[cfg(not(feature = "program-optimization"))]
    let committed = commit_publication_write(write).await;
    if let Err(error) = committed {
        let published = holds_publication(
            persistence.as_ref(),
            &core,
            &target_graph,
            &batch_id,
            &job,
            &result,
        )
        .await?;
        if !published {
            return Err(error);
        }
    }
    let completed = store
        .complete_publication_fenced(&job.job_id, worker_ref, epoch, unix_ms())
        .map_err(|error| error.to_string())?;
    let _ = completed;
    // RCA-federated F13: the INFO job-activity publish line (the claim line logs at
    // `execute_claim`, the run lines at the analytical executor) so the next latency
    // run can attribute a job's timeline instead of answering from silence.
    tracing::info!(job_id = %job.job_id, "analytics job result published");
    Ok(())
}

#[cfg(feature = "program-optimization")]
pub fn staged_program_promotion(
    job: &medulla_jobs::AnalyticsJob,
) -> Result<Option<ProgramRevisionIdentity>, String> {
    let output = job
        .output
        .as_ref()
        .ok_or_else(|| "program publication has no staged result".to_string())?;
    let mut selected = false;
    let mut identity = None;
    for row in &output.rows {
        let row_selected = row
            .get("selected")
            .and_then(serde_json::Value::as_bool)
            .unwrap_or(false);
        let value = row
            .get("promotion_identity")
            .cloned()
            .unwrap_or(serde_json::Value::Null);
        if !row_selected {
            if !value.is_null() {
                return Err(
                    "program promotion identity is attached to an unselected row".to_string(),
                );
            }
            continue;
        }
        if selected {
            return Err("program result has multiple selected rows".to_string());
        }
        selected = true;
        if value.is_null() {
            return Err("selected program row is missing promotion identity".to_string());
        }
        identity = Some(staged_program_identity(row, value)?);
    }
    Ok(identity)
}

#[cfg(feature = "program-optimization")]
fn staged_program_identity(
    row: &BTreeMap<String, serde_json::Value>,
    value: serde_json::Value,
) -> Result<ProgramRevisionIdentity, String> {
    let parsed: ProgramRevisionIdentity = serde_json::from_value(value)
        .map_err(|error| format!("program promotion identity is invalid: {error}"))?;
    parsed
        .validate()
        .map_err(|error| format!("program promotion identity is invalid: {error}"))?;
    if row.get("id").and_then(serde_json::Value::as_str) != Some(parsed.candidate_ref.as_str())
        || row.get("program_ref").and_then(serde_json::Value::as_str)
            != Some(parsed.program_ref.as_str())
    {
        return Err("program promotion identity does not match its selected row".to_string());
    }
    let row_policy = row
        .get("policy")
        .cloned()
        .ok_or_else(|| "selected program row is missing policy binding".to_string())?;
    let row_policy: PolicyEnvelope = serde_json::from_value(row_policy)
        .map_err(|error| format!("selected program policy binding is invalid: {error}"))?;
    let row_tool_policy_ref = row
        .get("tool_policy_ref")
        .and_then(serde_json::Value::as_str);
    let row_model_profile_ref = row
        .get("model_profile_ref")
        .and_then(serde_json::Value::as_str);
    if row_policy != parsed.policy
        || row_tool_policy_ref != parsed.tool_policy_ref.as_ref().map(OpaqueRef::as_str)
        || row_model_profile_ref != parsed.model_profile_ref.as_ref().map(OpaqueRef::as_str)
    {
        return Err(
            "program promotion identity does not match its policy/model bindings".to_string(),
        );
    }
    Ok(parsed)
}
