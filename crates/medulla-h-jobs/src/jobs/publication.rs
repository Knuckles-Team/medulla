//! Private implementation module for the analytics job handler.

#[cfg(all(feature = "jobs", feature = "raft"))]
use super::core::job_result_payload;
use super::*;
use medulla_h_jobs_executor_quality::jobs::prelude_jobs::*;
use medulla_h_jobs_executor_quality::jobs::prelude_server::*;
use medulla_h_jobs_executor_quality::jobs::prelude_std::*;
#[cfg(feature = "raft")]
#[cfg(test)]
use medulla_mutation_types::mutation_scope::MutationSurface;
#[cfg(feature = "raft")]
use medulla_raft::raft::RaftStateExt;

/// Transient scheduler-group PREPARE result. It is returned only to the trusted
/// coordinator; every subsequent Raft command carries it AEAD-sealed.
#[cfg(feature = "raft")]
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PreparedJobPublication {
    schema_version: u16,
    pub coordinator_id: String,
    pub target_graph: String,
    pub target_graph_type: medulla_protocol_types_result_contract::support_04::GraphType,
    job_id: String,
    worker_ref: String,
    lease_epoch: u64,
    result_ref: String,
    principal_ref: String,
    batch_id: String,
    claim_id: String,
    dataset_ref: String,
    methods: Vec<Method>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    owner: Option<String>,
    #[cfg(feature = "program-optimization")]
    promotion: Option<ProgramRevisionIdentity>,
}

/// Target-group COMMIT plan. Placement authority is frozen before it is sealed,
/// preventing a coordinator retry from silently changing participants.
#[cfg(feature = "raft")]
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct RoutedJobPublication {
    schema_version: u16,
    prepared: PreparedJobPublication,
    group_id: medulla_direct_state::direct_state::GroupId,
    placement_epoch: u64,
    fencing_token: Option<u64>,
}

/// Scheduler-group FINALIZE receipt. It contains no claim payload; the target
/// commit's success is represented by the fact this sealed command was proposed.
#[cfg(feature = "raft")]
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct FinalizeJobPublication {
    schema_version: u16,
    coordinator_id: String,
    job_id: String,
    worker_ref: String,
    lease_epoch: u64,
    result_ref: String,
}

#[cfg(feature = "raft")]
pub(super) fn valid_publication_scope(value: &str) -> bool {
    value.rsplit_once(':').is_some_and(|(namespace, digest)| {
        !namespace.is_empty()
            && digest.len() == 64
            && digest
                .bytes()
                .all(|byte| byte.is_ascii_digit() || matches!(byte, b'a'..=b'f'))
    })
}

#[cfg(feature = "raft")]
impl PreparedJobPublication {
    fn validate(&self) -> Result<(), String> {
        let coordinator_material = format!(
            "{}\0{}\0{}\0{}",
            self.job_id, self.worker_ref, self.lease_epoch, self.result_ref
        );
        let expected_coordinator = medulla_server_api::batch_compile::opaque_coordinator_key(
            "job-publication",
            &self.target_graph,
            &coordinator_material,
        );
        let batch_material = format!("{}\0{}", self.result_ref, self.job_id);
        let expected_batch = medulla_server_api::batch_compile::opaque_coordinator_key(
            "job-result",
            &self.target_graph,
            &batch_material,
        );
        if self.schema_version != JOB_PUBLICATION_PLAN_VERSION {
            return Err("unsupported job publication plan version".to_string());
        }
        if self.target_and_job_id_invalid()
            || self.lease_and_scope_invalid()
            || self.references_and_methods_invalid(&expected_coordinator, &expected_batch)
        {
            return Err("job publication plan is invalid".to_string());
        }
        let bytes = rmp_serde::to_vec_named(self).map_err(|error| error.to_string())?;
        if bytes.len() > MAX_JOB_PUBLICATION_PLAN_BYTES {
            return Err("job publication plan exceeds resource limits".to_string());
        }
        Ok(())
    }

    fn target_and_job_id_invalid(&self) -> bool {
        self.target_graph.is_empty()
            || self.target_graph.len() > 4_096
            || self.target_graph.chars().any(char::is_control)
            || self.job_id.is_empty()
            || self.job_id.len() > 256
            || self.job_id.chars().any(char::is_control)
    }

    fn lease_and_scope_invalid(&self) -> bool {
        self.lease_epoch == 0
            || !valid_publication_scope(&self.coordinator_id)
            || !valid_publication_scope(&self.worker_ref)
            || !valid_publication_scope(&self.principal_ref)
            || !valid_publication_scope(&self.batch_id)
    }

    fn references_and_methods_invalid(
        &self,
        expected_coordinator: &str,
        expected_batch: &str,
    ) -> bool {
        self.coordinator_id != expected_coordinator
            || self.batch_id != expected_batch
            || !is_opaque_result_ref(&self.result_ref)
            || !is_opaque_result_ref(&self.dataset_ref)
            || self.claim_id != medulla_jobs::claim::claim_node_id(&self.result_ref)
            || self.methods.is_empty()
            || self.methods.len() > 64
            || self
                .methods
                .iter()
                .any(|method| !matches!(method, Method::AddNode { .. } | Method::AddEdge { .. }))
            || self.promotion_invalid()
    }

    #[cfg(feature = "program-optimization")]
    fn promotion_invalid(&self) -> bool {
        self.promotion
            .as_ref()
            .is_some_and(|identity| identity.validate().is_err())
    }

    #[cfg(not(feature = "program-optimization"))]
    fn promotion_invalid(&self) -> bool {
        false
    }
}

#[cfg(feature = "raft")]
impl RoutedJobPublication {
    fn validate(&self) -> Result<(), String> {
        if self.schema_version != JOB_PUBLICATION_PLAN_VERSION {
            return Err("unsupported routed job publication plan version".to_string());
        }
        self.prepared.validate()?;
        if self
            .fencing_token
            .is_some_and(|token| token != self.group_id)
        {
            return Err("job publication placement fence is invalid".to_string());
        }
        Ok(())
    }
}

#[cfg(feature = "raft")]
impl FinalizeJobPublication {
    fn validate(&self) -> Result<(), String> {
        if self.schema_version != JOB_PUBLICATION_PLAN_VERSION
            || !valid_publication_scope(&self.coordinator_id)
            || self.job_id.is_empty()
            || self.job_id.len() > 256
            || !valid_publication_scope(&self.worker_ref)
            || self.lease_epoch == 0
            || !is_opaque_result_ref(&self.result_ref)
        {
            return Err("job publication finalize receipt is invalid".to_string());
        }
        Ok(())
    }
}

pub(super) fn publication_result(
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

/// Validate the target group's exact durable receipt against the publication
/// plan that requested it.  Transport validation proves that the response is a
/// committed mutation; this domain check proves that it is THIS job's graph
/// batch and terminal publication result.
#[cfg(feature = "raft")]
pub fn validate_job_publication_commit(
    prepared: &PreparedJobPublication,
    committed: &medulla_protocol_types::mutation_batch::MutationBatchCommit,
) -> Result<(), String> {
    prepared.validate()?;
    committed.validate()?;
    let batch = &committed.record.batch;
    if batch.batch_id != prepared.batch_id || batch.idempotency_key() != prepared.batch_id {
        return Err("job publication receipt has the wrong batch identity".to_string());
    }
    let expected_scope =
        medulla_mutation_types::mutation_scope::MutationScopeIdentity::fixed_graph(
            &prepared.target_graph,
            &prepared.target_graph,
            medulla_mutation_types::mutation_scope::COMPILED_BATCH_INCARNATION,
        )?;
    if batch.identity != expected_scope
        || committed.record.identity != expected_scope
        || committed.identity != expected_scope
    {
        return Err("job publication receipt has the wrong mutation scope identity".to_string());
    }
    #[cfg(feature = "program-optimization")]
    let promotion_value = prepared
        .promotion
        .as_ref()
        .map(serde_json::to_value)
        .transpose()
        .map_err(|error| error.to_string())?;
    let expected = publication_result(
        &prepared.claim_id,
        &prepared.dataset_ref,
        #[cfg(feature = "program-optimization")]
        promotion_value,
        #[cfg(not(feature = "program-optimization"))]
        None,
    );
    let expected = rmp_serde::to_vec_named(&expected).map_err(|error| error.to_string())?;
    if committed.record.result_msgpack.as_deref() != Some(expected.as_slice()) {
        return Err("job publication receipt has the wrong terminal result".to_string());
    }
    Ok(())
}

#[cfg(feature = "raft")]
pub(super) async fn prepare_consensus_job_publication(
    state: &Arc<RwLock<ServerState>>,
    job: &medulla_jobs::AnalyticsJob,
    worker_ref: &str,
    lease_epoch: u64,
) -> Result<Vec<u8>, String> {
    let (target_graph, target_graph_type, _core) =
        resolve_core_ref(state, &job.input_snapshot.graph)
            .await
            .ok_or_else(|| "analytics target graph is unavailable".to_string())?;
    let (confidence, calibration) = result_quality(job);
    let plan = medulla_jobs::plan_result_claim(job, confidence, calibration)?;
    let result_ref = job.result_ref();
    let coordinator_material = format!(
        "{}\0{}\0{}\0{}",
        job.job_id, worker_ref, lease_epoch, result_ref
    );
    let coordinator_id = medulla_server_api::batch_compile::opaque_coordinator_key(
        "job-publication",
        &target_graph,
        &coordinator_material,
    );
    let batch_material = format!("{}\0{}", result_ref, job.job_id);
    let batch_id = medulla_server_api::batch_compile::opaque_coordinator_key(
        "job-result",
        &target_graph,
        &batch_material,
    );
    let dataset_ref = job
        .output
        .as_ref()
        .map(|output| output.dataset_ref.clone())
        .ok_or_else(|| "staged analytics result is missing".to_string())?;
    #[cfg(feature = "program-optimization")]
    let promotion = staged_program_promotion(job)?;
    let prepared = PreparedJobPublication {
        schema_version: JOB_PUBLICATION_PLAN_VERSION,
        coordinator_id,
        target_graph,
        target_graph_type,
        job_id: job.job_id.clone(),
        worker_ref: worker_ref.to_string(),
        lease_epoch,
        result_ref,
        principal_ref: job.policy.actor.clone(),
        batch_id,
        claim_id: plan.claim_id,
        dataset_ref,
        methods: plan.methods,
        owner: job
            .output
            .as_ref()
            .and_then(|output| output.owner_agent.clone()),
        #[cfg(feature = "program-optimization")]
        promotion,
    };
    prepared.validate()?;
    rmp_serde::to_vec_named(&prepared).map_err(|error| error.to_string())
}

#[cfg(feature = "raft")]
pub fn decode_prepared_job_publication(bytes: &[u8]) -> Result<PreparedJobPublication, String> {
    if bytes.is_empty() || bytes.len() > MAX_JOB_PUBLICATION_PLAN_BYTES {
        return Err("job publication prepare result exceeds resource limits".to_string());
    }
    let prepared: PreparedJobPublication = medulla_types::msgpack::decode_bounded(
        bytes,
        medulla_types::msgpack::MsgpackLimits::new(
            MAX_JOB_PUBLICATION_PLAN_BYTES,
            1_000_000,
            medulla_types::msgpack::DEFAULT_MAX_DEPTH,
        ),
    )
    .map_err(|_| "job publication prepare result is invalid".to_string())?;
    prepared.validate()?;
    Ok(prepared)
}

#[cfg(feature = "raft")]
pub fn build_job_publication_commands(
    prepared: PreparedJobPublication,
    group_id: medulla_direct_state::direct_state::GroupId,
    placement_epoch: u64,
    fencing_token: Option<u64>,
) -> Result<(Vec<u8>, Vec<u8>), String> {
    prepared.validate()?;
    let finalize = FinalizeJobPublication {
        schema_version: JOB_PUBLICATION_PLAN_VERSION,
        coordinator_id: prepared.coordinator_id.clone(),
        job_id: prepared.job_id.clone(),
        worker_ref: prepared.worker_ref.clone(),
        lease_epoch: prepared.lease_epoch,
        result_ref: prepared.result_ref.clone(),
    };
    finalize.validate()?;
    let routed = RoutedJobPublication {
        schema_version: JOB_PUBLICATION_PLAN_VERSION,
        prepared,
        group_id,
        placement_epoch,
        fencing_token,
    };
    routed.validate()?;
    let commit = rmp_serde::to_vec_named(&routed).map_err(|error| error.to_string())?;
    let finalize = rmp_serde::to_vec_named(&finalize).map_err(|error| error.to_string())?;
    if commit.len() > MAX_JOB_PUBLICATION_PLAN_BYTES
        || finalize.len() > MAX_JOB_PUBLICATION_PLAN_BYTES
    {
        return Err("job publication command exceeds resource limits".to_string());
    }
    Ok((commit, finalize))
}

#[cfg(feature = "raft")]
pub(super) fn decode_routed_job_publication(bytes: &[u8]) -> Result<RoutedJobPublication, String> {
    if bytes.is_empty() || bytes.len() > MAX_JOB_PUBLICATION_PLAN_BYTES {
        return Err("job publication commit plan exceeds resource limits".to_string());
    }
    let plan: RoutedJobPublication = medulla_types::msgpack::decode_bounded(
        bytes,
        medulla_types::msgpack::MsgpackLimits::new(
            MAX_JOB_PUBLICATION_PLAN_BYTES,
            1_000_000,
            medulla_types::msgpack::DEFAULT_MAX_DEPTH,
        ),
    )
    .map_err(|_| "job publication commit plan is invalid".to_string())?;
    plan.validate()?;
    Ok(plan)
}

#[cfg(feature = "raft")]
pub(super) fn decode_finalize_job_publication(
    bytes: &[u8],
) -> Result<FinalizeJobPublication, String> {
    if bytes.is_empty() || bytes.len() > MAX_JOB_PUBLICATION_PLAN_BYTES {
        return Err("job publication finalize receipt exceeds resource limits".to_string());
    }
    let receipt: FinalizeJobPublication = medulla_types::msgpack::decode_bounded(
        bytes,
        medulla_types::msgpack::MsgpackLimits::new(
            MAX_JOB_PUBLICATION_PLAN_BYTES,
            64,
            medulla_types::msgpack::DEFAULT_MAX_DEPTH,
        ),
    )
    .map_err(|_| "job publication finalize receipt is invalid".to_string())?;
    receipt.validate()?;
    Ok(receipt)
}

#[cfg(feature = "raft")]
pub async fn apply_consensus_job_publication_commit(
    state: &Arc<RwLock<ServerState>>,
    request_id: u64,
    authority: &medulla_server_api_knob_config::RaftMutationContext,
    applying_group: medulla_direct_state::direct_state::GroupId,
    expected_coordinator_id: &str,
    plan_bytes: &[u8],
) -> Result<medulla_protocol_types::mutation_batch::MutationBatchCommit, String> {
    let plan = decode_routed_job_publication(plan_bytes)?;
    if plan.prepared.coordinator_id != expected_coordinator_id
        || plan.group_id != applying_group
        || plan.placement_epoch != authority.placement_epoch
        || plan.fencing_token != authority.fencing_token
    {
        return Err("job publication commit reached the wrong authority".to_string());
    }
    let (multi, core, persistence) = {
        let current = state.read().await;
        let multi = current
            .multi_raft()
            .ok_or_else(|| "job publication lost placement authority".to_string())?;
        let entry = current
            .registry
            .get(&plan.prepared.target_graph)
            .ok_or_else(|| "analytics target graph is unavailable".to_string())?;
        if entry.graph_type != plan.prepared.target_graph_type {
            return Err("analytics target graph type changed".to_string());
        }
        (multi, entry.core.clone(), current.persistence.clone())
    };
    let route = multi.route_graph(&plan.prepared.target_graph).await;
    if route.group != plan.group_id
        || route.epoch != plan.placement_epoch
        || route.placed.then_some(route.fencing_token()) != plan.fencing_token
    {
        return Err("job publication target placement changed".to_string());
    }
    #[cfg(feature = "program-optimization")]
    let promotion_identity = plan.prepared.promotion.as_ref();
    #[cfg(feature = "program-optimization")]
    let promotion_value = promotion_identity
        .map(serde_json::to_value)
        .transpose()
        .map_err(|error| error.to_string())?;
    let result = publication_result(
        &plan.prepared.claim_id,
        &plan.prepared.dataset_ref,
        #[cfg(feature = "program-optimization")]
        promotion_value,
        #[cfg(not(feature = "program-optimization"))]
        None,
    );
    let committed = commit_publication_write(PublicationWrite {
        persistence: persistence.as_ref(),
        core: &core,
        origin: medulla_server_mutation::mutation_batch::CommitOrigin {
            request_id,
            principal: Some(&plan.prepared.principal_ref),
        },
        target_graph: &plan.prepared.target_graph,
        batch_id: &plan.prepared.batch_id,
        methods: plan.prepared.methods,
        result: &result,
        attempt_nonce: authority.attempt_nonce,
        owner: plan.prepared.owner.as_deref(),
        #[cfg(feature = "program-optimization")]
        promotion: promotion_identity,
    })
    .await?;
    Ok(committed)
}

#[cfg(feature = "raft")]
pub async fn apply_consensus_job_publication_finalize(
    state: &Arc<RwLock<ServerState>>,
    committed_at_ms: u64,
    expected_coordinator_id: &str,
    receipt_bytes: &[u8],
) -> Result<ResultPayload, String> {
    let receipt = decode_finalize_job_publication(receipt_bytes)?;
    if receipt.coordinator_id != expected_coordinator_id {
        return Err("job publication finalize coordinator changed".to_string());
    }
    let persist_dir = state.read().await.persist_dir.clone();
    let store = job_store(persist_dir.as_deref())?;
    let committed_at_ms = i64::try_from(committed_at_ms)
        .map_err(|_| "job publication timestamp exceeds resource limits".to_string())?;
    let job = store
        .complete_publication_prepared(
            &receipt.job_id,
            &receipt.worker_ref,
            receipt.lease_epoch,
            &receipt.result_ref,
            committed_at_ms,
        )
        .map_err(|error| error.to_string())?;
    job_result_payload::<
        medulla_protocol_types_result_contract::result_contract::coordination::JobWorkerPublish,
    >(&job)
}

/// One analytics publication's durable graph write: where it commits, who it
/// is attributed to, the claimed methods and the result they record.
struct PublicationWrite<'a> {
    persistence: Option<&'a Arc<dyn medulla_server_api::api::persistence::PersistenceBackend>>,
    core: &'a Arc<medulla_graph_core::graph::GraphCore>,
    origin: medulla_server_mutation::mutation_batch::CommitOrigin<'a>,
    target_graph: &'a str,
    batch_id: &'a str,
    methods: Vec<Method>,
    result: &'a ResultPayload,
    attempt_nonce: Option<medulla_types_contract::contract::Nonce>,
    /// The agent the job runs for; every node the write adds is owned by it.
    owner: Option<&'a str>,
    #[cfg(feature = "program-optimization")]
    promotion: Option<&'a ProgramRevisionIdentity>,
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
async fn commit_publication_write(
    mut write: PublicationWrite<'_>,
) -> Result<medulla_protocol_types::mutation_batch::MutationBatchCommit, String> {
    if let Some(owner) = write.owner {
        stamp_owner(&mut write.methods, owner)?;
    }
    #[cfg(feature = "program-optimization")]
    if let Some(identity) = write.promotion {
        return medulla_server_mutation::mutation_batch::commit_program_promotion(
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
        .await;
    }
    medulla_server_mutation::mutation_batch::commit_internal_graph_methods(
        medulla_server_mutation::mutation_batch::InternalGraphCommitRequest::new(
            write.persistence,
            write.core,
            write.origin,
            write.target_graph,
            write.batch_id,
            write.methods,
            write.result,
        )
        .with_attempt_nonce(write.attempt_nonce),
    )
    .await
}

pub(super) async fn publish_staged_result(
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
    let batch_id = medulla_server_api::batch_compile::opaque_coordinator_key(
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
    commit_publication_write(PublicationWrite {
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
        #[cfg(feature = "program-optimization")]
        promotion: promotion_identity.as_ref(),
    })
    .await?;
    let completed = store
        .complete_publication_fenced(&job.job_id, worker_ref, epoch, unix_ms())
        .map_err(|error| error.to_string())?;
    let _ = completed;
    Ok(())
}

#[cfg(all(test, feature = "raft"))]
mod publication_receipt_tests {
    use super::*;

    fn prepared() -> PreparedJobPublication {
        let target_graph = "publication-receipt-graph";
        let result_ref = native_opaque_ref("job_result", "publication-receipt-result");
        let job_id = "publication-receipt-job";
        let worker_ref = native_opaque_ref("worker", "publication-receipt-worker");
        let lease_epoch = 1;
        let coordinator_id = medulla_server_api::batch_compile::opaque_coordinator_key(
            "job-publication",
            target_graph,
            &format!("{job_id}\0{worker_ref}\0{lease_epoch}\0{result_ref}"),
        );
        let batch_id = medulla_server_api::batch_compile::opaque_coordinator_key(
            "job-result",
            target_graph,
            &format!("{result_ref}\0{job_id}"),
        );
        PreparedJobPublication {
            schema_version: JOB_PUBLICATION_PLAN_VERSION,
            coordinator_id,
            target_graph: target_graph.to_string(),
            target_graph_type: medulla_protocol_types_result_contract::support_04::GraphType::Agent,
            job_id: job_id.to_string(),
            worker_ref,
            lease_epoch,
            result_ref: result_ref.clone(),
            principal_ref: native_opaque_ref("principal", "publication-receipt-principal"),
            batch_id,
            claim_id: medulla_jobs::claim::claim_node_id(&result_ref),
            dataset_ref: native_opaque_ref("dataset", "publication-receipt-dataset"),
            methods: vec![Method::AddNode {
                node_id: "publication-receipt-claim".to_string(),
                properties_msgpack: rmp_serde::to_vec_named(&serde_json::json!({
                    "type": "Claim",
                    "family": "job"
                }))
                .unwrap(),
            }],
            owner: None,
            #[cfg(feature = "program-optimization")]
            promotion: None,
        }
    }

    fn receipt_for(
        prepared: &PreparedJobPublication,
    ) -> medulla_protocol_types::mutation_batch::MutationBatchCommit {
        let batch = medulla_server_api::batch_compile::compile_methods(
            medulla_server_api::batch_compile::CompileBatch {
                status_writer: medulla_types::edit_machine::StatusWriter::Caller,
                batch_id: &prepared.batch_id,
                request_id: 11,
                attempt_nonce: None,
                principal: Some(&prepared.principal_ref),
                tenant: &prepared.target_graph,
                graph: &prepared.target_graph,
                placement_epoch: 0,
                idempotency_key: &prepared.batch_id,
                expected_graph_version: Some(0),
                fencing_token: None,
                created_at_ms: 17,
                default_surface: MutationSurface::Job,
                authoritative_state: None,
            },
            prepared.methods.clone(),
        )
        .unwrap();
        let identity = batch.identity.clone();
        let result = publication_result(
            &prepared.claim_id,
            &prepared.dataset_ref,
            #[cfg(feature = "program-optimization")]
            None,
            #[cfg(not(feature = "program-optimization"))]
            None,
        );
        medulla_protocol_types::mutation_batch::MutationBatchCommit {
            record: medulla_protocol_types::mutation_batch::MutationBatchRecord {
                batch,
                identity: identity.clone(),
                status: medulla_protocol_types::mutation_batch::MutationBatchStatus::Committed,
                committed_version:
                    medulla_mutation_types::mutation_scope::CommittedVersion::Graph {
                        source: 0,
                        target: 1,
                    },
                result_msgpack: Some(rmp_serde::to_vec_named(&result).unwrap()),
                committed_at_ms: 17,
            },
            identity,
            replayed: false,
        }
    }

    #[test]
    fn publication_receipt_is_bound_to_plan_batch_graph_and_result() {
        let prepared = prepared();
        let receipt = receipt_for(&prepared);
        validate_job_publication_commit(&prepared, &receipt).unwrap();

        let mut wrong_batch = receipt.clone();
        wrong_batch.record.batch.batch_id.push_str("-other");
        assert!(validate_job_publication_commit(&prepared, &wrong_batch).is_err());

        let mut wrong_result = receipt;
        wrong_result.record.result_msgpack = Some(
            rmp_serde::to_vec_named(&publication_result(
                "jobclaim:other",
                &prepared.dataset_ref,
                #[cfg(feature = "program-optimization")]
                None,
                #[cfg(not(feature = "program-optimization"))]
                None,
            ))
            .unwrap(),
        );
        assert!(validate_job_publication_commit(&prepared, &wrong_result).is_err());

        let wrong_tenant =
            medulla_mutation_types::mutation_scope::MutationScopeIdentity::fixed_graph(
                "other-publication-tenant",
                &prepared.target_graph,
                medulla_mutation_types::mutation_scope::COMPILED_BATCH_INCARNATION,
            )
            .unwrap();
        let mut wrong_tenant_receipt = receipt_for(&prepared);
        wrong_tenant_receipt.record.batch.identity = wrong_tenant.clone();
        wrong_tenant_receipt.record.identity = wrong_tenant.clone();
        wrong_tenant_receipt.identity = wrong_tenant;
        assert!(validate_job_publication_commit(&prepared, &wrong_tenant_receipt).is_err());

        let wrong_incarnation =
            medulla_mutation_types::mutation_scope::MutationScopeIdentity::fixed_graph(
                &prepared.target_graph,
                &prepared.target_graph,
                "epistemic-graph:mutation-batch-compiler:wrong-incarnation",
            )
            .unwrap();
        let mut wrong_incarnation_receipt = receipt_for(&prepared);
        wrong_incarnation_receipt.record.batch.identity = wrong_incarnation.clone();
        wrong_incarnation_receipt.record.identity = wrong_incarnation.clone();
        wrong_incarnation_receipt.identity = wrong_incarnation;
        assert!(validate_job_publication_commit(&prepared, &wrong_incarnation_receipt).is_err());
    }
}
