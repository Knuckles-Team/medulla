//! Private implementation module for the analytics job handler.

use medulla_jobs::model::JobState;
use medulla_jobs::store::JobStore;
use medulla_jobs::TypedJobResult;
use medulla_protocol_types_result_contract::support_04::Response;
#[cfg(feature = "raft")]
use medulla_protocol_types_result_contract::support_04::ResultPayload;
use medulla_server_api::state::ServerState;
use medulla_work_types::jobs::JobResult;

use super::*;
#[cfg(feature = "knowledge-batch")]
use medulla_h_jobs_executor_quality::jobs::native_validation::validate_native_job_result;

#[allow(clippy::too_many_arguments)]
pub(super) fn handle_worker_stage(
    store: &JobStore,
    req_id: u64,
    caller: Option<&str>,
    verified_worker_context: bool,
    worker_instance: &str,
    job_id: &str,
    lease_epoch: u64,
    result: JobResult,
) -> Response {
    let worker_ref = match worker_ref(caller, verified_worker_context, worker_instance) {
        Ok(value) => value,
        Err(error) => return Response::err(req_id, error),
    };
    let result = typed_result_from_wire(result);
    if let Err(error) = validate_remote_result_privacy(&result) {
        return Response::err(req_id, error);
    }
    let current = match store.get(job_id) {
        Ok(job) => job,
        Err(error) => return Response::err(req_id, job_refusal(&error)),
    };
    #[cfg(feature = "knowledge-batch")]
    if let Err(error) = validate_native_job_result(&current, &result) {
        return Response::err(req_id, error);
    }
    if worker_stage_already_matches(&current, &worker_ref, lease_epoch, &result) {
        return job_response::<
            medulla_protocol_types_result_contract::result_contract::coordination::JobWorkerStage,
        >(req_id, &current);
    }
    match store.stage_result_fenced(job_id, &worker_ref, lease_epoch, result, unix_ms()) {
        Ok(job) => job_response::<
            medulla_protocol_types_result_contract::result_contract::coordination::JobWorkerStage,
        >(req_id, &job),
        Err(error) => Response::err(req_id, job_refusal(&error)),
    }
}

/// Whether a worker's re-submitted stage result is byte-identical to an
/// already-`Succeeded` job for the SAME worker/lease — an idempotent retry
/// that should replay the existing job rather than re-stage.
pub(super) fn worker_stage_already_matches(
    current: &medulla_jobs::AnalyticsJob,
    worker_ref: &str,
    lease_epoch: u64,
    result: &TypedJobResult,
) -> bool {
    matches!(&current.state, JobState::Succeeded { .. })
        && current.last_worker_ref == worker_ref
        && current.lease_epoch == lease_epoch
        && current.output.as_ref() == Some(result)
}

pub(super) async fn handle_worker_publish(
    state: &Arc<RwLock<ServerState>>,
    store: &Arc<JobStore>,
    ctx: WorkerRequestCtx<'_>,
    job_id: &str,
    lease_epoch: u64,
) -> Response {
    let WorkerRequestCtx {
        req_id,
        caller,
        verified_worker_context,
        worker_instance,
    } = ctx;
    let worker_ref = match worker_ref(caller, verified_worker_context, worker_instance) {
        Ok(value) => value,
        Err(error) => return Response::err(req_id, error),
    };
    let job = match store.get(job_id) {
        Ok(job) => job,
        Err(error) => return Response::err(req_id, job_refusal(&error)),
    };
    if worker_publish_already_succeeded(&job, &worker_ref, lease_epoch) {
        return job_response::<
            medulla_protocol_types_result_contract::result_contract::coordination::JobWorkerPublish,
        >(req_id, &job);
    }
    let job = match require_publishing_lease(store, req_id, job_id, &worker_ref, lease_epoch) {
        Ok(job) => job,
        Err(response) => return *response,
    };
    #[cfg(feature = "raft")]
    if let Some(response) =
        publish_via_consensus_if_replicated(state, req_id, &job, &worker_ref, lease_epoch).await
    {
        return response;
    }
    finalize_local_publish(state, store, job, &worker_ref, lease_epoch, job_id, req_id).await
}

/// Publish a job's staged result locally (non-consensus path) and reload the
/// job record for the response.
#[allow(clippy::too_many_arguments)]
pub(super) async fn finalize_local_publish(
    state: &Arc<RwLock<ServerState>>,
    store: &Arc<JobStore>,
    job: medulla_jobs::AnalyticsJob,
    worker_ref: &str,
    lease_epoch: u64,
    job_id: &str,
    req_id: u64,
) -> Response {
    let lease = job.state.lease().cloned();
    match publish_staged_result(state, store, job, worker_ref, lease_epoch).await {
        Ok(()) => match store.get(job_id) {
            Ok(job) => job_response::<
                medulla_protocol_types_result_contract::result_contract::coordination::JobWorkerPublish,
            >(req_id, &job),
            Err(error) => Response::err(req_id, job_refusal(&error)),
        },
        Err(error) => {
            if let Some(lease) = lease {
                fail_refused_publication(store, job_id, &lease, &error);
            }
            Response::err(req_id, error)
        }
    }
}

/// Whether the job is already `Succeeded` for this SAME worker/lease — an
/// idempotent retry that should replay the existing job rather than re-verify
/// the lease and republish.
pub(super) fn worker_publish_already_succeeded(
    job: &medulla_jobs::AnalyticsJob,
    worker_ref: &str,
    lease_epoch: u64,
) -> bool {
    matches!(&job.state, JobState::Succeeded { .. })
        && job.last_worker_ref == worker_ref
        && job.lease_epoch == lease_epoch
}

/// Verify the worker's fenced lease and require the job be in `Publishing`
/// state — the only state a publish may proceed from.
pub(super) fn require_publishing_lease(
    store: &JobStore,
    req_id: u64,
    job_id: &str,
    worker_ref: &str,
    lease_epoch: u64,
) -> Result<medulla_jobs::AnalyticsJob, Box<Response>> {
    match store.verify_lease(job_id, worker_ref, lease_epoch, unix_ms()) {
        Ok(job) if matches!(&job.state, JobState::Publishing { .. }) => Ok(job),
        Ok(job) => Err(Box::new(Response::err(
            req_id,
            format!(
                "worker publication requires Publishing, got {}",
                medulla_types_contract::transition_refused::MachineState::stored(job.state.stage())
            ),
        ))),
        Err(error) => Err(Box::new(Response::err(req_id, job_refusal(&error)))),
    }
}

/// If this process is applying replicated Raft entries, prepare the
/// consensus job-publication command instead of publishing locally.
/// `None` means the caller should proceed with the local publish path.
#[cfg(feature = "raft")]
pub(super) async fn publish_via_consensus_if_replicated(
    state: &Arc<RwLock<ServerState>>,
    req_id: u64,
    job: &medulla_jobs::AnalyticsJob,
    worker_ref: &str,
    lease_epoch: u64,
) -> Option<Response> {
    if !medulla_kernel::kernel::dispatch_support::is_replicated_apply() {
        return None;
    }
    Some(
        match prepare_consensus_job_publication(state, job, worker_ref, lease_epoch).await {
            Ok(prepared) => Response::ok(req_id, ResultPayload::Raw(prepared)),
            Err(error) => Response::err(req_id, error),
        },
    )
}

pub(super) fn handle_worker_cancel(
    store: &JobStore,
    req_id: u64,
    caller: Option<&str>,
    verified_worker_context: bool,
    worker_instance: &str,
    job_id: &str,
    lease_epoch: u64,
) -> Response {
    let worker_ref = match worker_ref(caller, verified_worker_context, worker_instance) {
        Ok(value) => value,
        Err(error) => return Response::err(req_id, error),
    };
    if let Ok(job) = store.get(job_id) {
        if matches!(&job.state, JobState::Cancelled { .. })
            && job.last_worker_ref == worker_ref
            && job.lease_epoch == lease_epoch
        {
            return job_response::<
                medulla_protocol_types_result_contract::result_contract::coordination::JobWorkerCancel,
            >(req_id, &job);
        }
    }
    match store.mark_cancelled_fenced(job_id, &worker_ref, lease_epoch, unix_ms()) {
        Ok(job) => job_response::<
            medulla_protocol_types_result_contract::result_contract::coordination::JobWorkerCancel,
        >(req_id, &job),
        Err(error) => Response::err(req_id, job_refusal(&error)),
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn handle_worker_fail(
    store: &JobStore,
    req_id: u64,
    caller: Option<&str>,
    verified_worker_context: bool,
    worker_instance: &str,
    job_id: &str,
    lease_epoch: u64,
    reason_code: &str,
) -> Response {
    let worker_ref = match worker_ref(caller, verified_worker_context, worker_instance) {
        Ok(value) => value,
        Err(error) => return Response::err(req_id, error),
    };
    if !medulla_h_jobs_executor_quality::jobs::executor_claim::FAILURE_CODES.contains(&reason_code)
    {
        return Response::err(req_id, "analytics worker failure code is invalid");
    }
    if let Ok(job) = store.get(job_id) {
        if matches!(
            &job.state,
            JobState::Submitted { .. } | JobState::Backoff { .. } | JobState::Failed { .. }
        ) && job.last_worker_ref == worker_ref
            && job.lease_epoch == lease_epoch
        {
            return job_response::<
                medulla_protocol_types_result_contract::result_contract::coordination::JobWorkerFail,
            >(req_id, &job);
        }
    }
    match store.fail_attempt_fenced(job_id, &worker_ref, lease_epoch, reason_code, unix_ms()) {
        Ok(job) => job_response::<
            medulla_protocol_types_result_contract::result_contract::coordination::JobWorkerFail,
        >(req_id, &job),
        Err(error) => Response::err(req_id, job_refusal(&error)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec: MEDULLA-DURABLE-KERNEL-R082.8
    #[test]
    fn kernel_cancelled_is_not_an_accepted_failure_code() {
        let dir = tempfile::tempdir().unwrap();
        let store = super::super::core::open_job_store(dir.path()).expect("job store opens");
        let fail = |code: &str| {
            handle_worker_fail(
                &store,
                1,
                Some("worker"),
                true,
                "instance",
                "job-none",
                1,
                code,
            )
        };
        let cancelled = fail("kernel_cancelled");
        let outside = fail("not_a_code");
        assert!(cancelled.error.is_some());
        assert_eq!(
            cancelled.error, outside.error,
            "refused like any code outside the set"
        );
        assert_eq!(cancelled.error_detail, outside.error_detail);
        // A code of the closed set passes the code check and reaches the store, which
        // refuses the unknown job with a different reason.
        for code in medulla_h_jobs_executor_quality::jobs::executor_claim::FAILURE_CODES {
            let reached = fail(code);
            assert!(
                reached.error != cancelled.error || reached.error_detail != cancelled.error_detail,
                "{code} is accepted as a failure code"
            );
        }
    }
}
