//! Private implementation module for the analytics job handler.

use medulla_jobs::model::AnalyticsJob;
use medulla_jobs::store::JobStore;
#[cfg(feature = "knowledge-batch")]
use medulla_jobs::TypedJobResult;
use medulla_protocol_types::protocol::Method;
use medulla_protocol_types_result_contract::support_04::{Response, ResultPayload};
use medulla_types_contract::contract::Nonce;

use super::*;
use medulla_h_jobs_executor_quality::jobs::prelude_std::*;
use medulla_mutation_types::mutation_scope::DurabilityDomain;
use medulla_mutation_types::mutation_scope::MutationSurface;

/// Lazily-opened local projection of the consensus-owned analytics scheduler. A
/// served process must have the configured persistence root; there is no process-temp
/// scheduler authority that can disappear or diverge during coordinator failover.
pub(super) fn job_store(persist_dir: Option<&str>) -> Result<Arc<JobStore>, String> {
    let persist_path = job_persistence_path(persist_dir)?;
    medulla_jobs::store::process_job_store(persist_path, || open_job_store(persist_path))
}

fn job_persistence_path(persist_dir: Option<&str>) -> Result<&Path, String> {
    persist_dir
        .filter(|value| !value.is_empty())
        .map(Path::new)
        .ok_or_else(|| {
            "analytics jobs require a configured durable persistence directory".to_string()
        })
}

pub(super) fn open_job_store(persist_path: &Path) -> Result<Arc<JobStore>, String> {
    let authority = medulla_kernel::store_authority::process_authority();
    let proof = authority.proof();
    JobStore::open_in_dir(
        persist_path,
        authority.as_ref(),
        authority.principal(),
        &proof,
    )
    .map(|store| {
        store.set_claim_pacing(claim_pacing_from_knobs());
        medulla_h_jobs_executor_quality::jobs::report_jobs_without_authority(&store);
        Arc::new(store)
    })
    .map_err(|_| "analytics job projection is unavailable".to_string())
}

/// The startup-loaded `claim_pacing.*` knobs (MEDULLA-PLACEMENT-R750.753),
/// indexed like `PriorityClass::ALL`: foreground, normal, low, background.
fn claim_pacing_from_knobs() -> medulla_jobs::ClaimPacing {
    let k = medulla_server_api_knob_config::knob_config::knobs();
    medulla_jobs::ClaimPacing {
        per_class: [
            (
                k.claim_pacing_foreground_capacity,
                k.claim_pacing_foreground_refill_per_s,
            ),
            (
                k.claim_pacing_normal_capacity,
                k.claim_pacing_normal_refill_per_s,
            ),
            (k.claim_pacing_low_capacity, k.claim_pacing_low_refill_per_s),
            (
                k.claim_pacing_background_capacity,
                k.claim_pacing_background_refill_per_s,
            ),
        ],
    }
}

/// Whether the caller queued the task `job` (MEDULLA-DURABLE-KERNEL-R072.2). A task names its
/// tenant as the queue does, by its plain name, and its actor by the plain name or, when a
/// schedule queued it, by the persistence id. A page of an ingest queue belongs to its ingest
/// job and is no task of the caller.
fn owns_task(authority: &CarrierAuthority, job: &AnalyticsJob) -> bool {
    use medulla_server_api_knob_config::mutation_batch::identity_metadata::principal_persistence_id;
    let Some(queue) = job
        .algo
        .family
        .strip_prefix(medulla_jobs::TASK_FAMILY_PREFIX)
    else {
        return false;
    };
    let actor = job.policy.actor.as_str();
    medulla_source_types_machine::ingest_job::ingest_lane_of_queue(queue).is_none()
        && job.policy.tenant == authority.log_owner().0
        && (actor == authority.actor_scope()
            || principal_persistence_id(actor) == authority.actor_scope())
}

/// A job the caller does not own, and one of another graph, answers as an absent one.
pub(super) const JOB_NOT_FOUND: &str = "JOB_NOT_FOUND";
const JOB_ABSENT: &str = "JOB_NOT_FOUND: analytics job not found or not owned by caller";

pub(super) fn owned_job(
    store: &JobStore,
    authority: &CarrierAuthority,
    job_id: &str,
) -> Result<AnalyticsJob, String> {
    let job = store.get(job_id).map_err(|_| JOB_ABSENT.to_string())?;
    if authority.owns(&job.policy.tenant, &job.policy.actor) || owns_task(authority, &job) {
        Ok(job)
    } else {
        medulla_kernel::metrics::process().access_denied();
        Err(JOB_ABSENT.to_string())
    }
}

pub(super) fn compile_job_batch(
    store: &JobStore,
    req_id: u64,
    authority: &CarrierAuthority,
    attempt_nonce: Option<Nonce>,
    method: &Method,
) -> Result<(MutationBatch, u64), String> {
    // The caller's own namespace still keys the BATCH -- so two tenants' job
    // requests never collide on a batch id or an idempotency key -- but it must
    // NOT key the mutation SCOPE. `JobStore` is one process-wide native store
    // whose owner scope is bound once at `open()` to
    // `analytics_job_scope_identity()`, and `verify_scope` refuses any batch
    // naming a different identity. Deriving the identity from
    // `authority.tenant_scope()` / `authority.namespace(..)` (plus the generic
    // `COMPILED_BATCH_INCARNATION`) therefore mismatched on all three fields and
    // failed EVERY call with "jobs redb error: mutation capability does not serve
    // this scope" -- the whole `Method::AnalyticsJob` wire surface was
    // uncommittable. `JobStore::mutation_version` already ignores both of its
    // arguments for the same reason (one store, one scope, one version).
    //
    // Per-caller isolation is unaffected: it is enforced by
    // `authority.owns(&job.policy.tenant, &job.policy.actor)` on the job row
    // (see `owned_job` above), which is where it belongs -- not by the physical
    // scope identity of a store that has exactly one.
    let scope = authority.namespace("analytics-jobs", "control");
    let identity =
        medulla_jobs::analytics_job_scope_identity().map_err(|error| error.to_string())?;
    let expected = store
        .mutation_version(authority.tenant_scope(), &scope)
        .map_err(|error| error.to_string())?;
    let batch_id = medulla_server_api::batch_compile::opaque_request_key(
        "analytics-job",
        &scope,
        req_id,
        method,
    );
    let now = medulla_kernel::kernel::dispatch_support::authoritative_now_ms();
    let batch = medulla_server_api::batch_compile::compile_opaque_method_in_scope(
        medulla_server_api::batch_compile::CompileBatch {
            status_writer: medulla_types::edit_machine::StatusWriter::Caller,
            batch_id: &batch_id,
            request_id: req_id,
            attempt_nonce,
            principal: Some(authority.actor_scope()),
            tenant: identity.tenant().as_str(),
            graph: &scope,
            placement_epoch: 0,
            idempotency_key: &batch_id,
            expected_graph_version: Some(expected),
            fencing_token: None,
            created_at_ms: now,
            default_surface: MutationSurface::Job,
            authoritative_state: None,
        },
        method,
        MutationSurface::Job,
        DurabilityDomain::AnalyticsJob,
        "analytics_job_operation",
        Some(identity.clone()),
    )?;
    Ok((batch, now))
}

pub(super) fn job_response<M>(req_id: u64, job: &medulla_jobs::AnalyticsJob) -> Response
where
    M: medulla_protocol_types_result_contract::result_contract::MethodResult<
        Body = medulla_protocol_types_result_contract::result_contract::coordination::AnalyticsJobRecord,
    >,
{
    match job_result_payload::<M>(job) {
        Ok(result) => Response::ok(req_id, result),
        Err(e) => Response::err(req_id, format!("job serialization failed: {e}")),
    }
}

pub(super) fn job_result_payload<M>(
    job: &medulla_jobs::AnalyticsJob,
) -> Result<ResultPayload, String>
where
    M: medulla_protocol_types_result_contract::result_contract::MethodResult<
        Body = medulla_protocol_types_result_contract::result_contract::coordination::AnalyticsJobRecord,
    >,
{
    let (record, _input_payload) = job_record(job)?;
    ResultPayload::of::<M>(record)
}

/// The durable `JobPolicy` fields the declared wire record does not carry: the
/// originator's authority record (MEDULLA-PLACEMENT-R790.1: captured at enqueue and
/// stored with the job, read only by the runner's re-check, MEDULLA-IDENTITY-R761.1)
/// and the housekeeping marker (MEDULLA-PLACEMENT-R790.2). Both are engine-internal:
/// a job reader never sees the originator's scope set or delegation chain.
const ENGINE_INTERNAL_POLICY_FIELDS: [&str; 2] = ["authority", "housekeeping"];

/// Project a durable job onto its declared wire record, strictly, split from its
/// executor payload. Executor payloads are durable implementation detail: even
/// governed, pseudonymized inputs are only ever handed to the claiming worker.
/// The policy's engine-internal fields ([`ENGINE_INTERNAL_POLICY_FIELDS`]) are
/// dropped the same way; every other durable field must match the declared record.
pub(super) fn job_record(
    job: &medulla_jobs::AnalyticsJob,
) -> Result<
    (
        medulla_protocol_types_result_contract::result_contract::coordination::AnalyticsJobRecord,
        Option<Vec<u8>>,
    ),
    String,
> {
    let mut value = serde_json::to_value(job).map_err(|error| error.to_string())?;
    if let Some(object) = value.as_object_mut() {
        object.remove("input_payload");
        if let Some(policy) = object
            .get_mut("policy")
            .and_then(serde_json::Value::as_object_mut)
        {
            for field in ENGINE_INTERNAL_POLICY_FIELDS {
                policy.remove(field);
            }
        }
    }
    let record = serde_json::from_value(value)
        .map_err(|error| format!("job record does not match its declared projection: {error}"))?;
    Ok((record, job.input_payload.clone()))
}

/// Resolve a completed typed job result for the shared KnowledgeBatch stream.
/// The graph already passed graph ACL and placement checks before this helper is
/// called; matching the immutable input graph prevents a job id from becoming a
/// cross-tenant read handle. The job is the caller's own, as for `JobStatus`: another one, whose
/// result may hold rows the caller does not read, answers like a missing one
/// (MEDULLA-IDENTITY-R944).
#[cfg(feature = "knowledge-batch")]
pub(crate) fn knowledge_stream_result(
    persist_dir: &Option<String>,
    authority: &CarrierAuthority,
    graph: &str,
    job_id: &str,
) -> Result<(medulla_jobs::AnalyticsJob, TypedJobResult), String> {
    let store = job_store(persist_dir.as_deref())?;
    let job = owned_job(&store, authority, job_id)?;
    if job.input_snapshot.graph != native_opaque_ref("graph", graph) {
        return Err(JOB_ABSENT.to_string());
    }
    if !matches!(job.state, medulla_jobs::JobState::Succeeded { .. }) {
        return Err("INVALID_ARGUMENT: the analytics job has no committed result yet".to_string());
    }
    let result = job
        .output
        .clone()
        .ok_or_else(|| "analytics result is missing".to_string())?;
    result.validate()?;
    Ok((job, result))
}

#[cfg(test)]
mod job_record_tests {
    use super::job_record;
    use medulla_jobs::model::{
        AlgoVersion, AnalyticsJob, InputSnapshotHandle, JobAuthority, JobPolicy, JobState,
        RetryPolicy,
    };

    fn job(policy: JobPolicy) -> AnalyticsJob {
        AnalyticsJob {
            job_id: "job-record-projection".to_string(),
            input_snapshot: InputSnapshotHandle::new("eg:graph:job-record", 1),
            policy,
            algo: AlgoVersion {
                family: "mining.association".to_string(),
                algorithm: "fpgrowth".to_string(),
                params_digest: "params".to_string(),
                code_version: "test".to_string(),
                env_version: "test".to_string(),
            },
            input_payload: Some(b"executor-only".to_vec()),
            retry: RetryPolicy::default(),
            state: JobState::Submitted { checkpoint: None },
            lease_epoch: 0,
            last_worker_ref: String::new(),
            routing: Vec::new(),
            output: None,
            created_at_ms: 0,
            updated_at_ms: 0,
        }
    }

    // spec: MEDULLA-PLACEMENT-R790.1
    #[test]
    fn a_job_with_an_authority_record_projects_onto_the_declared_record_without_it() {
        let authority = JobAuthority {
            originator: "principal:originator".to_string(),
            tenant: "tenant-a".to_string(),
            scopes: vec!["jobs:submit".to_string()],
            delegation: vec!["engine:runner".to_string()],
            run: None,
        };
        for (authority, housekeeping) in [(Some(authority), false), (None, true)] {
            let durable = job(JobPolicy {
                tenant: "tenant-a".to_string(),
                actor: "principal:originator".to_string(),
                authority,
                housekeeping,
                ..JobPolicy::default()
            });
            let (record, payload) = job_record(&durable).expect("the record projects");
            assert_eq!(record.job_id, durable.job_id);
            assert_eq!(record.policy.tenant, "tenant-a");
            assert_eq!(payload, durable.input_payload);
            let wire = serde_json::to_value(&record).unwrap();
            let policy = wire["policy"].as_object().unwrap();
            assert!(!policy.contains_key("authority"), "{wire}");
            assert!(!policy.contains_key("housekeeping"), "{wire}");
            assert!(!wire.to_string().contains("jobs:submit"), "{wire}");
        }
    }

    /// The served job status — the record a job reader gets — never carries the
    /// authority record or the housekeeping marker, even when the durable policy
    /// holds both.
    // spec: MEDULLA-PLACEMENT-R790.1
    #[test]
    fn the_served_job_status_never_carries_the_authority_or_the_housekeeping_marker() {
        use medulla_protocol_types_result_contract::result_contract::coordination::JobStatus;
        use medulla_protocol_types_result_contract::support_04::ResultPayload;
        let durable = job(JobPolicy {
            tenant: "tenant-a".to_string(),
            actor: "principal:originator".to_string(),
            authority: Some(JobAuthority {
                originator: "principal:originator".to_string(),
                tenant: "tenant-a".to_string(),
                scopes: vec!["jobs:submit".to_string()],
                delegation: vec!["engine:runner".to_string()],
                run: None,
            }),
            housekeeping: true,
            ..JobPolicy::default()
        });
        let response = super::job_response::<JobStatus>(7, &durable);
        assert!(response.error.is_none(), "{response:?}");
        let wire: serde_json::Value = match response.result {
            Some(ResultPayload::Json(value)) => value,
            Some(ResultPayload::Raw(bytes)) => {
                rmp_serde::from_slice(&bytes).expect("the record decodes")
            }
            other => panic!("the status answers one typed record: {other:?}"),
        };
        let policy = wire["policy"]
            .as_object()
            .expect("the record carries its policy");
        assert_eq!(policy["tenant"], "tenant-a");
        assert!(!policy.contains_key("authority"), "{wire}");
        assert!(!policy.contains_key("housekeeping"), "{wire}");
        let text = wire.to_string();
        for internal in ["jobs:submit", "engine:runner"] {
            assert!(
                !text.contains(internal),
                "{internal} reached a reader: {wire}"
            );
        }
    }
}
