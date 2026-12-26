//! Private implementation module for the analytics job handler.

use medulla_jobs::model::JobState;
use medulla_jobs::store::JobStore;

use super::*;
use medulla_handler_jobs_workers::jobs::executor_claim::PUBLICATION_CONFLICT;
use medulla_handler_jobs_workers::jobs::prelude_std::*;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct AnalyticsWorkerTiming {
    pub(super) lease_ms: u64,
    pub(super) poll_ms: u64,
}

/// The scheduler policy in force, read the way `worker_ttl_ms` reads it: the stored
/// setting, else the policy built from the startup knobs. It sizes the colocated pool
/// and sets its lease and poll timing (MEDULLA-DURABLE-KERNEL-R082.9). An error already
/// carries its code (`SCHEDULER_CONFIG_INVALID` or `INTERNAL`).
pub(super) async fn analytics_pool_config(
    state: &Arc<RwLock<ServerState>>,
) -> Result<medulla_work_types::scheduler_config::SchedulerConfig, String> {
    let store = {
        let current = state.read().await;
        medulla_persistence_state_stores::scheduler_config_store::shared_scheduler_config_store(
            &current,
        )
        .map_err(|error| format!("INTERNAL: {error}"))?
    };
    medulla_handler_jobs_workers::scheduler_config::effective_config(&store)
}

/// Start the optional bounded colocated executor pool. Setting the count to zero
/// leaves execution to authenticated remote workers using the coordinator ops. The pool
/// keeps the timing it starts with; the next process start reads the policy in force. `started`
/// is the mark of the state the workers serve, so each state starts its own pool once.
pub(super) fn ensure_job_workers(
    started: &OnceLock<()>,
    state: Arc<RwLock<ServerState>>,
    store: Arc<JobStore>,
    config: &medulla_work_types::scheduler_config::SchedulerConfig,
) {
    let timing = AnalyticsWorkerTiming {
        lease_ms: config.analytics_lease_ms,
        poll_ms: config.analytics_poll_ms,
    };
    let workers = config.analytics_workers as usize;
    started.get_or_init(|| {
        // Gauge state must advance when leases expire even if no worker or
        // client RPC arrives. This coordinator task is deliberately independent
        // of the pool size so remote-only deployments remain autoscalable.
        let metric_store = store.clone();
        medulla_observe::lifecycle::spawn_until_stopped(async move {
            loop {
                refresh_job_metrics(&metric_store);
                tokio::time::sleep(Duration::from_secs(1)).await;
            }
        });
        super::schedule_tick::ensure_schedule_tick(state.clone());
        for slot in 0..workers {
            medulla_observe::lifecycle::spawn_until_stopped(worker_loop(
                state.clone(),
                store.clone(),
                slot,
                timing,
            ));
        }
        // The one colocated downtime worker (MEDULLA-DURABLE-KERNEL-R101.7); a remote-only
        // deployment (zero analytics workers) runs none.
        if workers > 0 {
            medulla_observe::lifecycle::spawn_until_stopped(
                super::downtime_worker::downtime_worker_loop(state.clone(), store.clone(), timing),
            );
        }
    });
}

pub(super) fn refresh_job_metrics(store: &JobStore) {
    if let Ok((ready, active, publishing)) = store.metric_counts(unix_ms()) {
        medulla_kernel::metrics::process().set_analytics_job_counts(ready, active, publishing);
    }
}

pub(super) async fn worker_loop(
    state: Arc<RwLock<ServerState>>,
    store: Arc<JobStore>,
    slot: usize,
    timing: AnalyticsWorkerTiming,
) {
    let worker_ref = medulla_server_batch_compile::batch_compile::digest::opaque_coordinator_key(
        "analytics-worker",
        "native",
        &slot.to_string(),
    );
    let capabilities: Vec<_> = [
        Some(opaque_worker_capability("mining.association")),
        Some(opaque_worker_capability("pool:default")),
        program_optimization_capability(),
    ]
    .into_iter()
    .flatten()
    .collect();
    let quota = tenant_worker_quota();
    loop {
        if super::wait_while_held(&state, timing.poll_ms).await {
            continue;
        }
        // The heavy capabilities of this host come from its declaration in the commons graph,
        // read before every claim; a read error skips the poll rather than claiming without it
        // (MEDULLA-PLACEMENT-R004.3).
        let declared = match super::host_capabilities::declared_for(
            &state,
            medulla_server_authentication::auth::node_identity(),
        )
        .await
        {
            Ok(declared) => super::host_capabilities::heavy_capability_strings(&declared),
            Err(_) => {
                tokio::time::sleep(Duration::from_millis(timing.poll_ms)).await;
                continue;
            }
        };
        let routing = match super::host_capabilities::routing_evidence(
            &state,
            medulla_server_authentication::auth::node_identity(),
        )
        .await
        {
            Ok(routing) => routing,
            Err(_) => {
                tokio::time::sleep(Duration::from_millis(timing.poll_ms)).await;
                continue;
            }
        };
        let claimable: Vec<String> = capabilities.iter().cloned().chain(declared).collect();
        match store.claim_next_routed(
            &worker_ref,
            &claimable,
            unix_ms(),
            timing.lease_ms,
            quota,
            &routing,
        ) {
            Ok(Some(claim)) => {
                let job_id = claim.job.job_id.clone();
                let lease = claim.lease.clone();
                // The claim runs outside a request: its notes of unreadable stored data are its own.
                let (outcome, _) = medulla_server_api::request_scope::watched(execute_claim(
                    &state, &store, claim,
                ))
                .await;
                if let Err(error) = outcome {
                    settle_failed_claim(&store, &job_id, &lease, &error);
                }
            }
            Ok(None) | Err(_) => tokio::time::sleep(Duration::from_millis(timing.poll_ms)).await,
        }
    }
}

/// End a job whose publication `error` says that its key holds another operation; answers
/// whether it did. Every other publication error leaves the job to be published again.
pub(super) fn fail_refused_publication(
    store: &JobStore,
    job_id: &str,
    lease: &medulla_jobs::model::WorkerLease,
    error: &str,
) -> bool {
    if !error.contains("IDEMPOTENCY_CONFLICT") {
        return false;
    }
    let ended = store.fail_terminal_fenced(
        job_id,
        &lease.worker_ref,
        lease.epoch,
        PUBLICATION_CONFLICT,
        unix_ms(),
    );
    tracing::error!(
        job_id = %job_id,
        %error,
        ended = ended.is_ok(),
        "analytics job failed: the result of an earlier run may already be stored, look at the \
         graph before you start the job again"
    );
    ended.is_ok()
}

/// The checkpoint label of a job that waits because its result could not be stored.
const PUBLICATION_WAITING: &str = "publication_waiting";

/// Settle the claim of `job_id` after its execution failed. Compute failures consume the
/// current attempt and obey durable retry backoff. A failed publication waits and runs again
/// until the result is stored, but a publication whose key already holds another operation fails
/// the job: every replay meets the same refusal.
pub(super) fn settle_failed_claim(
    store: &JobStore,
    job_id: &str,
    lease: &medulla_jobs::model::WorkerLease,
    error: &str,
) {
    if let Ok(current) = store.get(job_id) {
        match current.state {
            JobState::Running { .. } => {
                tracing::warn!(job_id = %job_id, %error, "analytics job attempt failed");
                let _ = fail_attempt(
                    store,
                    job_id,
                    &lease.worker_ref,
                    lease.epoch,
                    "worker_execution_failed",
                    unix_ms(),
                );
            }
            JobState::Publishing { .. }
                if fail_refused_publication(store, job_id, lease, error) => {}
            JobState::Publishing { .. } => {
                // A job waits at most a minute, so every tenth try is one line in ten minutes.
                let tries = current.lease_epoch;
                if tries < 10 || tries.is_multiple_of(10) {
                    tracing::warn!(
                        job_id = %job_id,
                        tries,
                        %error,
                        "analytics job result could not be stored; the job waits and runs again"
                    );
                }
                let checkpoint = medulla_jobs::model::Checkpoint {
                    label: PUBLICATION_WAITING.to_string(),
                    ..current.state.checkpoint().cloned().unwrap_or_default()
                };
                let _ = store.release_publication_lease_fenced(
                    job_id,
                    &lease.worker_ref,
                    lease.epoch,
                    checkpoint,
                    unix_ms(),
                );
            }
            _ => {}
        }
    }
}

/// The program-optimization capability, advertised only by builds that carry the handler.
fn program_optimization_capability() -> Option<String> {
    #[cfg(feature = "program-optimization")]
    {
        Some(opaque_worker_capability("program.optimization"))
    }
    #[cfg(not(feature = "program-optimization"))]
    {
        None
    }
}
