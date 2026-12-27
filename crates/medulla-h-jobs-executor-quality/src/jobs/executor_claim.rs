//! Private implementation module for the analytics job handler.

use medulla_jobs::model::{Checkpoint, JobState};
use medulla_jobs::store::{JobStore, WorkerClaim};
use medulla_mining::mining::association;
use medulla_work_types::jobs::JobKind;

use super::prelude_std::*;
use super::*;

/// How often a running kernel's job status is polled, in milliseconds: the lease divided
/// by three, never above 5000 and never zero (MEDULLA-DURABLE-KERNEL-R082.7).
pub fn status_tick_ms(lease_ms: u64) -> u64 {
    (lease_ms / 3).clamp(1, 5_000)
}

/// The graph holds another operation under the publication key of this job, so its result can
/// not be published and is not computed again.
pub const PUBLICATION_CONFLICT: &str = "publication_conflict";

/// The computation needs more memory or steps than the configuration gives one call. A repeat
/// needs the same, so the job ends at once (MEDULLA-FEDERATED-QUERY-R770.1).
pub const WORK_LIMIT_EXCEEDED: &str = "work_limit_exceeded";

/// The closed set of failure codes a colocated attempt records
/// (MEDULLA-DURABLE-KERNEL-R082.8). A failure record carries one of these and nothing
/// else: no payload text, endpoint or identity. `pub` since the crate split: the
/// origin crate's worker_publish tests re-point here (MEDULLA-CONTRACT-R076.3).
pub const FAILURE_CODES: &[&str] = &[
    "invalid_payload",
    "kernel_failure",
    "deadline_exceeded",
    "cpu_budget_exceeded",
    "worker_execution_failed",
    "downtime_budget_exhausted",
    "downtime_body_missing",
    PUBLICATION_CONFLICT,
    WORK_LIMIT_EXCEEDED,
    // MEDULLA-IDENTITY-R761.1: the typed codes of an authority verdict, recorded verbatim
    // as the wire tokens. A verdict is a fact about identity, never retried.
    "JOB_AUTHORITY_REVOKED",
    "JOB_AUTHORITY_NARROWED",
];

/// Release a failed fenced attempt under one code of [`FAILURE_CODES`] at `now_ms`. The
/// store sets the durable retry time from `RetryPolicy.backoff_ms` and ends the job
/// at `max_attempts`; a code outside the closed set is refused before any write.
pub fn fail_attempt(
    store: &JobStore,
    job_id: &str,
    worker_ref: &str,
    epoch: u64,
    code: &str,
    now_ms: i64,
) -> Result<medulla_jobs::AnalyticsJob, String> {
    if !FAILURE_CODES.contains(&code) {
        return Err(format!("failure code {code} is outside the closed set"));
    }
    store
        .fail_attempt_fenced(job_id, worker_ref, epoch, code, now_ms)
        .map_err(|error| error.to_string())
}

/// End a job failed under a typed authority verdict (MEDULLA-IDENTITY-R761.1). A verdict
/// is a fact about the originator's identity, not a transient execution fault: the job ends
/// failed at once through [`JobStore::fail_terminal_fenced`], never entering backoff. A code
/// outside the closed set is refused before any write.
pub(super) fn fail_authority_verdict(
    store: &JobStore,
    job_id: &str,
    worker_ref: &str,
    epoch: u64,
    code: &str,
    now_ms: i64,
) -> Result<(), String> {
    if !FAILURE_CODES.contains(&code) {
        return Err(format!("failure code {code} is outside the closed set"));
    }
    store
        .fail_terminal_fenced(job_id, worker_ref, epoch, code, now_ms)
        .map_err(|error| error.to_string())?;
    Ok(())
}

pub async fn execute_claim(
    state: &Arc<RwLock<ServerState>>,
    store: &Arc<JobStore>,
    claim: WorkerClaim,
) -> Result<(), String> {
    let worker_ref = claim.lease.worker_ref.clone();
    let epoch = claim.lease.epoch;
    let job_id = claim.job.job_id.clone();
    // RCA-federated F13: the INFO job-activity claim line (the run line logs at the
    // analytical executor, the publish line in `publish_staged_result`) so the next
    // latency run can attribute a job's timeline instead of answering from silence.
    tracing::info!(job_id = %job_id, "analytics job claim executing");
    let staged = if matches!(&claim.job.state, JobState::Publishing { .. }) {
        claim.job
    } else {
        // MEDULLA-IDENTITY-R761.1: the runner re-checks the job's authority record before
        // any execution. A revoked or narrowed originator ends the job failed under the
        // typed code; a recordless job holds no authority to run under.
        match super::job_authority::gate(state, &claim.job).await {
            super::job_authority::JobAuthorityGate::Run => {}
            super::job_authority::JobAuthorityGate::Fail(code) => {
                fail_authority_verdict(store, &job_id, &worker_ref, epoch, code, unix_ms())?;
                return Ok(());
            }
        }
        let payload = claim
            .job
            .input_payload
            .clone()
            .ok_or_else(|| "analytics input payload is unavailable".to_string())?;
        let kind: JobKind = medulla_types::msgpack::decode_bounded(
            &payload,
            medulla_types::msgpack::MsgpackLimits::new(
                MAX_JOB_INPUT_BYTES,
                MAX_JOB_INPUT_ITEMS,
                medulla_types::msgpack::DEFAULT_MAX_DEPTH,
            ),
        )
        .map_err(|_| "analytics input decoding failed".to_string())?;
        let (transactions, min_support, min_confidence, algorithm) = match kind {
            JobKind::MineAssociate {
                transactions,
                min_support,
                min_confidence,
                algorithm,
            } => (transactions, min_support, min_confidence, algorithm),
            JobKind::DatasetProfile {
                dataset,
                columns,
                #[cfg(feature = "federation-sql")]
                owner_scope,
                #[cfg(not(feature = "federation-sql"))]
                    owner_scope: _,
                tenant_scope,
                tenant,
                agent,
            } => {
                return execute_profile_claim(
                    state,
                    store,
                    &claim.job,
                    &worker_ref,
                    epoch,
                    ProfileTarget {
                        dataset,
                        columns,
                        #[cfg(feature = "federation-sql")]
                        owner_scope,
                        tenant_scope,
                        tenant,
                        agent,
                    },
                )
                .await;
            }
            JobKind::QualityEvaluate {
                target,
                tenant_scope,
                tenant,
                agent,
                ..
            } => {
                return execute_quality_claim(
                    state,
                    store,
                    &claim.job,
                    &worker_ref,
                    epoch,
                    QualityTarget {
                        target,
                        tenant_scope,
                        tenant,
                        agent,
                    },
                )
                .await;
            }
            JobKind::SourceQueryLogIngest {
                source,
                owner_scope,
                tenant_scope,
            } => {
                return execute_query_log_claim(
                    state,
                    store,
                    &claim.job,
                    &worker_ref,
                    epoch,
                    QueryLogTarget {
                        source,
                        owner_scope,
                        tenant_scope,
                    },
                )
                .await;
            }
            JobKind::UsageCluster {
                term_bindings,
                tenant_scope,
                ..
            } => {
                return execute_usage_cluster_claim(
                    state,
                    store,
                    &claim.job,
                    &worker_ref,
                    epoch,
                    UsageClusterTarget {
                        term_bindings: term_bindings
                            .into_iter()
                            .map(|binding| (binding.asset, binding.term))
                            .collect(),
                        tenant_scope,
                    },
                )
                .await;
            }
            JobKind::AnalyticalQuery { query, agent, .. } => {
                return execute_analytical_claim(
                    state,
                    store,
                    &claim.job,
                    &worker_ref,
                    epoch,
                    AnalyticalTarget { query, agent },
                )
                .await;
            }
            // MEDULLA-PLACEMENT-R790.2: the one job runner executes every background actor —
            // a dispatch job's body is one engine-internal method, dispatched under the job's
            // own recorded authority.
            JobKind::Dispatch {
                graph,
                method_msgpack,
            } => {
                return execute_dispatch_claim(
                    state,
                    store,
                    &claim.job,
                    &worker_ref,
                    epoch,
                    DispatchTarget {
                        graph,
                        method_msgpack,
                    },
                )
                .await;
            }
            #[cfg(feature = "program-optimization")]
            JobKind::ProgramOptimize {
                request_msgpack,
                agent,
            } => {
                return execute_program_claim(
                    state,
                    store,
                    &claim.job,
                    &worker_ref,
                    epoch,
                    payload,
                    request_msgpack,
                    agent,
                )
                .await;
            }
            // `jobs` always compiles the variant in; without this crate's
            // executor the claim fails closed.
            #[cfg(not(feature = "program-optimization"))]
            JobKind::ProgramOptimize { .. } => {
                return Err("program optimization jobs are not built into this worker".to_string());
            }
        };
        let algorithm = parse_algorithm(&algorithm)?;
        store
            .checkpoint_fenced(
                &job_id,
                &worker_ref,
                epoch,
                Checkpoint {
                    progress: 0.1,
                    label: "mining".to_string(),
                    state_blob: Some(payload),
                    updated_at_ms: unix_ms(),
                },
                unix_ms(),
            )
            .map_err(|error| error.to_string())?;

        let cancellation = Arc::new(AtomicBool::new(false));
        let kernel_token = cancellation.clone();
        let limits = medulla_graph_algos::work_limits::work_limits();
        let room = medulla_mining::mining::room::Room {
            bytes: limits.mining_bytes,
            steps: limits.mining_steps,
        };
        let mut kernel = medulla_kernel::kernel::dispatch_support::spawn_blocking(move || {
            let mined = room.within(|| {
                association::mine_labeled_cancellable(
                    &transactions,
                    min_support,
                    min_confidence,
                    algorithm,
                    kernel_token,
                )
            });
            match mined {
                Ok(Ok(rules)) => Ok(rules),
                Ok(Err(_)) => Err("kernel_failure"),
                Err(_) => Err(WORK_LIMIT_EXCEEDED),
            }
        });
        let began = Instant::now();
        // The status tick and the lease renewal follow the claim's own lease:
        // `min(5000 ms, lease_ms / 3)` (MEDULLA-DURABLE-KERNEL-R082.7).
        let lease_ms = u64::try_from(
            claim
                .lease
                .expires_at_ms
                .saturating_sub(claim.lease.acquired_at_ms),
        )
        .unwrap_or(0)
        .max(1);
        let mut ticker = tokio::time::interval(Duration::from_millis(status_tick_ms(lease_ms)));
        let mut stop_reason: Option<&'static str> = None;
        let rules = loop {
            tokio::select! {
                joined = &mut kernel => {
                    match joined {
                        Ok(Ok(rules)) if stop_reason.is_none() => break rules,
                        Ok(Err(WORK_LIMIT_EXCEEDED)) if stop_reason.is_none() => {
                            let _ = store.fail_terminal_fenced(
                                &job_id, &worker_ref, epoch, WORK_LIMIT_EXCEEDED, unix_ms(),
                            );
                            return Ok(());
                        }
                        Ok(Err(_)) | Ok(Ok(_)) => {
                            match stop_reason {
                                Some("cancelled") => {
                                    let _ = store.mark_cancelled_fenced(
                                        &job_id, &worker_ref, epoch, unix_ms(),
                                    );
                                }
                                // A lost lease is not a failure code: the attempt is no
                                // longer ours to record, and the fence refuses the write.
                                Some(reason) => {
                                    let _ = fail_attempt(
                                        store, &job_id, &worker_ref, epoch, reason, unix_ms(),
                                    );
                                }
                                None => {
                                    let _ = fail_attempt(
                                        store, &job_id, &worker_ref, epoch, "kernel_failure", unix_ms(),
                                    );
                                }
                            }
                            return Ok(());
                        }
                        Err(_) => {
                            let _ = fail_attempt(
                                store, &job_id, &worker_ref, epoch, "kernel_failure", unix_ms(),
                            );
                            return Ok(());
                        }
                    }
                }
                _ = ticker.tick() => {
                    let now = unix_ms();
                    let current = match store.get(&job_id) {
                        Ok(job) => job,
                        Err(_) => {
                            cancellation.store(true, Ordering::Relaxed);
                            stop_reason = Some("lease_lost");
                            continue;
                        }
                    };
                    let cpu_exceeded = current
                        .policy
                        .resources
                        .cpu_ms
                        .or(current.policy.quota_cpu_ms)
                        .is_some_and(|limit| began.elapsed().as_millis() as u64 >= limit);
                    stop_reason = if current.state.cancel_requested() {
                        Some("cancelled")
                    } else if current.deadline_exceeded(now) {
                        Some("deadline_exceeded")
                    } else if cpu_exceeded {
                        Some("cpu_budget_exceeded")
                    } else {
                        None
                    };
                    if stop_reason.is_some() {
                        cancellation.store(true, Ordering::Relaxed);
                    } else if store
                        .renew_lease(&job_id, &worker_ref, epoch, now, lease_ms)
                        .is_err()
                    {
                        cancellation.store(true, Ordering::Relaxed);
                        stop_reason = Some("lease_lost");
                    }
                }
            }
        };
        let now = unix_ms();
        store
            .checkpoint_fenced(
                &job_id,
                &worker_ref,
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
        let result = typed_association_result(&claim.job, &rules)?;
        store
            .stage_result_fenced(&job_id, &worker_ref, epoch, result, unix_ms())
            .map_err(|error| error.to_string())?
    };

    publish_staged_result(state, store, staged, &worker_ref, epoch).await
}
