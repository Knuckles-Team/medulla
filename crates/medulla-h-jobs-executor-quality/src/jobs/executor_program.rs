//! Private implementation module for the analytics job handler.

use medulla_jobs::model::Checkpoint;
use medulla_jobs::store::JobStore;
#[cfg(feature = "program-optimization")]
use medulla_modality::OpaqueRef;
#[cfg(feature = "program-optimization")]
use medulla_program::{NativeCompiler, OptimizationRequest, ProgramRevisionIdentity};
use medulla_server_api::state::ServerState;

use super::prelude_std::*;
use super::*;

#[cfg(feature = "program-optimization")]
#[allow(clippy::too_many_arguments)]
pub(super) async fn execute_program_claim(
    state: &Arc<RwLock<ServerState>>,
    store: &Arc<JobStore>,
    job: &medulla_jobs::AnalyticsJob,
    worker_ref: &str,
    epoch: u64,
    payload: Vec<u8>,
    request_msgpack: Vec<u8>,
    agent: String,
) -> Result<(), String> {
    let request: OptimizationRequest = medulla_types::msgpack::decode_bounded(
        &request_msgpack,
        medulla_types::msgpack::MsgpackLimits::new(
            MAX_JOB_INPUT_BYTES,
            MAX_JOB_INPUT_ITEMS,
            medulla_types::msgpack::DEFAULT_MAX_DEPTH,
        ),
    )
    .map_err(|_| "program optimization input decoding failed".to_string())?;
    store
        .checkpoint_fenced(
            &job.job_id,
            worker_ref,
            epoch,
            Checkpoint {
                progress: 0.1,
                label: "optimizing".to_string(),
                state_blob: Some(payload),
                updated_at_ms: unix_ms(),
            },
            unix_ms(),
        )
        .map_err(|error| error.to_string())?;

    let skipped_without_run = request
        .score_source
        .as_ref()
        .map_or(0, |source| source.skipped_without_run);
    let promotion_program = request.program.clone();
    let promotion_corpus = request.corpus.clone();
    let promotion_seed = request.budget.seed;
    let Some(optimization) =
        run_program_kernel(store, &job.job_id, worker_ref, epoch, request).await?
    else {
        return Ok(());
    };

    let promotion_identity = program_promotion_identity(
        state,
        job,
        &optimization,
        &promotion_program,
        &promotion_corpus,
        promotion_seed,
    )
    .await?;

    let now = unix_ms();
    store
        .checkpoint_fenced(
            &job.job_id,
            worker_ref,
            epoch,
            Checkpoint {
                progress: 0.9,
                label: "computed".to_string(),
                state_blob: None,
                updated_at_ms: now,
            },
            now,
        )
        .map_err(|error| error.to_string())?;
    let result = typed_program_result(
        job,
        &optimization,
        promotion_identity.as_ref(),
        &promotion_program.policy,
        skipped_without_run,
    )?
    .with_owner_agent(Some(agent));
    let staged = store
        .stage_result_fenced(&job.job_id, worker_ref, epoch, result, unix_ms())
        .map_err(|error| error.to_string())?;
    publish_staged_result(state, store, staged, worker_ref, epoch).await
}

#[cfg(feature = "program-optimization")]
async fn program_promotion_identity(
    state: &Arc<RwLock<ServerState>>,
    job: &medulla_jobs::AnalyticsJob,
    optimization: &medulla_program::OptimizationResult,
    program: &medulla_program::ProgramRevision,
    corpus: &medulla_program::TrainingCorpus,
    seed: u64,
) -> Result<Option<ProgramRevisionIdentity>, String> {
    if optimization.stage
        != medulla_decision_outcome_types::decision::promotion::RevisionStage::Evaluated
    {
        return Ok(None);
    }
    let active_revision_ref = current_program_active_revision_ref(
        state,
        &job.policy.tenant,
        &job.input_snapshot.graph,
        &program.program_ref,
    )
    .await?;
    let promotion_result_ref = OpaqueRef::new(job.result_ref())
        .map_err(|_| "program promotion result identity is invalid".to_string())?;
    optimization
        .selected_candidate()
        .map(|candidate| {
            ProgramRevisionIdentity::from_candidate_with_binding(
                program,
                candidate,
                active_revision_ref,
                medulla_program::ProgramResultInput {
                    result_ref: promotion_result_ref,
                    dataset_ref: OpaqueRef::new(job.input_snapshot.dataset_ref.clone())
                        .map_err(|_| medulla_program::ProgramError::InvalidCommit)?,
                    content_digest: job.input_snapshot.content_digest.clone(),
                    snapshot_version: job.input_snapshot.version,
                },
                medulla_program::ProgramCorpusBinding {
                    corpus_ref: corpus.corpus_ref.clone(),
                    snapshot_version: corpus.snapshot_version,
                },
                seed,
            )
            .map(|identity| {
                identity
                    .with_held_out(optimization.held_out.clone())
                    .with_dev_score(corpus.dev_score_ppm())
                    .with_front_digest(
                        optimization
                            .front
                            .as_ref()
                            .map(|front| front.digest.clone()),
                    )
            })
        })
        .transpose()
        .map_err(|error| format!("program promotion identity failed: {error}"))
}

#[cfg(feature = "program-optimization")]
async fn run_program_kernel(
    store: &JobStore,
    job_id: &str,
    worker_ref: &str,
    epoch: u64,
    request: OptimizationRequest,
) -> Result<Option<medulla_program::OptimizationResult>, String> {
    let cancellation = Arc::new(AtomicBool::new(false));
    let kernel_token = cancellation.clone();
    // The reflective front is bounded by registry knob `front.max_size`
    // (MEDULLA-DECISION-ENGINE-R800.3); the kernel crate carries no knob.
    let front_max_size =
        usize::try_from(medulla_server_api_knob_config::knob_config::knobs().front_max_size)
            .unwrap_or(usize::MAX);
    let mut kernel = medulla_kernel::kernel::dispatch_support::spawn_blocking(move || {
        NativeCompiler::compile_with_front_bound(&request, &kernel_token, front_max_size)
    });
    let began = Instant::now();
    let mut ticker = tokio::time::interval(Duration::from_millis(250));
    let mut stop_reason: Option<&'static str> = None;
    let optimization = loop {
        tokio::select! {
            joined = &mut kernel => {
                match joined {
                    Ok(Ok(result)) if stop_reason.is_none() => break result,
                    Ok(Ok(_)) | Ok(Err(medulla_program::ProgramError::Cancelled)) => {
                        finish_cancelled_kernel(store, job_id, worker_ref, epoch, stop_reason);
                        return Ok(None);
                    }
                    Ok(Err(_)) | Err(_) => {
                        finish_failed_kernel(store, job_id, worker_ref, epoch);
                        return Ok(None);
                    }
                }
            }
            _ = ticker.tick() => {
                let now = unix_ms();
                let current = match store.get(job_id) {
                    Ok(current) => current,
                    Err(_) => {
                        cancellation.store(true, Ordering::Relaxed);
                        stop_reason = Some("lease_lost");
                        continue;
                    }
                };
                stop_reason = program_stop_reason(&current, &began, now);
                if stop_reason.is_some() {
                    cancellation.store(true, Ordering::Relaxed);
                } else if store
                    .renew_lease(job_id, worker_ref, epoch, now, 60_000)
                    .is_err()
                {
                    cancellation.store(true, Ordering::Relaxed);
                    stop_reason = Some("lease_lost");
                }
            }
        }
    };
    Ok(Some(optimization))
}

#[cfg(feature = "program-optimization")]
fn finish_cancelled_kernel(
    store: &JobStore,
    job_id: &str,
    worker_ref: &str,
    epoch: u64,
    stop_reason: Option<&str>,
) {
    match stop_reason {
        Some("cancelled") => {
            let _ = store.mark_cancelled_fenced(job_id, worker_ref, epoch, unix_ms());
        }
        Some(reason) => {
            let _ = store.fail_attempt_fenced(job_id, worker_ref, epoch, reason, unix_ms());
        }
        None => {
            let _ =
                store.fail_attempt_fenced(job_id, worker_ref, epoch, "kernel_failure", unix_ms());
        }
    }
}

#[cfg(feature = "program-optimization")]
fn finish_failed_kernel(store: &JobStore, job_id: &str, worker_ref: &str, epoch: u64) {
    let _ = store.fail_attempt_fenced(job_id, worker_ref, epoch, "kernel_failure", unix_ms());
}

#[cfg(feature = "program-optimization")]
fn program_stop_reason(
    current: &medulla_jobs::AnalyticsJob,
    began: &Instant,
    now: i64,
) -> Option<&'static str> {
    let cpu_exceeded = current
        .policy
        .resources
        .cpu_ms
        .or(current.policy.quota_cpu_ms)
        .is_some_and(|limit| began.elapsed().as_millis() as u64 >= limit);
    if current.state.cancel_requested() {
        Some("cancelled")
    } else if current.deadline_exceeded(now) {
        Some("deadline_exceeded")
    } else if cpu_exceeded {
        Some("cpu_budget_exceeded")
    } else {
        None
    }
}

/// The champion revision of `program_ref` in the job's tenant: the target of
/// the governed pointer `champion:program:<program_ref>`, read through the one
/// pointer read the decide handlers also use (MEDULLA-DECISION-ENGINE-R805.8).
/// `None` while no champion has been moved in; the named revision must resolve
/// in `graph` as a complete durable revision chain.
#[cfg(feature = "program-optimization")]
pub(super) async fn current_program_active_revision_ref(
    state: &Arc<RwLock<ServerState>>,
    tenant: &str,
    graph: &str,
    program_ref: &OpaqueRef,
) -> Result<Option<OpaqueRef>, String> {
    let (_, _, core) = resolve_core_ref(state, graph)
        .await
        .ok_or_else(|| "program promotion target graph is unavailable".to_string())?;
    let store = medulla_persistence_records::agent_library::shared_agent_library(state).await?;
    let subject = medulla_decision_policy_types::decision::held_out::RevisionSubject::Program {
        program_ref: program_ref.as_str().to_string(),
    };
    let (_, pointer) = medulla_persistence_records::decision_jobs::read_pointer(
        &store,
        tenant,
        &subject.pointer_key(),
    )?;
    let Some(target) = pointer.target() else {
        return Ok(None);
    };
    let revision_ref = OpaqueRef::new(target.to_string())
        .map_err(|_| "program champion revision identity is invalid".to_string())?;
    if revision_ref.namespace() != "program_revision" {
        return Err("program champion revision identity has the wrong namespace".to_string());
    }
    let revision = medulla_server_mutation::mutation_batch::resolve_program_promotion_identity(
        &core,
        &revision_ref,
    )?;
    if revision.program_ref != *program_ref {
        return Err("program champion has a different program identity".to_string());
    }
    Ok(Some(revision_ref))
}
