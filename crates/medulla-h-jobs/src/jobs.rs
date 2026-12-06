//! The durable analytics-job plane's protocol surface (CONCEPT:INT-P2-1, feature
//! `jobs`): `Method::AnalyticsJob { op }` — submit/status/cancel/resume over
//! `medulla-jobs`'s redb-backed `AnalyticsJob` state machine.
//!
//! NOT graph-scoped: jobs are keyed by `job_id` in the consensus-owned analytics
//! control range and projected into local `jobs.redb`, so this module self-routes
//! `dispatch.rs`'s top-level match, ahead of the per-graph `dispatch_graph_op`
//! chain — see that module's doc + `src/server/mutation.rs`'s native-coordinator
//! inventory.
//!
//! ## Why this file never calls `GraphReadAuthority::filter_view`/`project_core`
//!
//! `handle_submit` resolves the target graph's `Arc<GraphCore>` and calls
//! `check_graph_access(..., AccessLevel::Read)` — a COARSE, graph-LEVEL ACL
//! check ("does this caller have any access to this graph at all?") — plus
//! `core.version()`, used ONLY to stamp the job's immutable input-snapshot
//! handle (CONCEPT:INT-P2-1: a client cannot forge which graph-version a job
//! ran against). Neither is a per-row decision, and today neither NEEDS to be:
//! [`reads_graph_rows_server_side`] is an exhaustive, no-wildcard match proving
//! (at compile time — a new `JobKind` variant without an arm here fails to
//! build) that no shipped `JobKind` reads a node/edge property from `core`.
//! `MineAssociate` mines only caller-supplied `transactions`; `ProgramOptimize`
//! submits an opaque request a REMOTE WORKER later claims and executes under
//! its OWN independently authenticated session (see "Distributed execution
//! contract" below) — this handler never touches the worker's read path. The one
//! exception is a `ProgramOptimize` request that names a score source: its
//! `:Score` rows are read at submit by `score_source::program_score_rows`, which
//! always goes through `GraphReadAuthority::project_core`, never the raw core
//! (MEDULLA-DECISION-ENGINE-R813.3).
//! `handle_submit` also runtime-checks this classification (fail-closed, not a
//! debug-only assert) before ever destructuring `kind`, so a FUTURE
//! graph-reading `JobKind` that is marked `true` here but not yet wired
//! through `GraphReadAuthority::project_core` is refused rather than silently
//! served unfiltered.
//!
//! ## Distributed execution contract
//!
//! A bounded worker pool claims durable work by renewable lease and monotonically
//! increasing fencing epoch. The association kernel observes cooperative
//! cancellation inside its inner loops. Every clustered worker transition crosses
//! Raft, including claims, renewals, checkpoints, staging and publication. Complete
//! output is staged as a typed
//! KnowledgeBatch result before evidence-bearing claims are committed through the
//! universal MutationBatch gateway; only that successful publication can move a
//! job from `Publishing` to terminal `Succeeded`. Expired compute leases consume
//! retry attempts, whereas an expired publication lease safely replays the same
//! deterministic claim batch without recomputing or discarding the staged result.

use medulla_kernel::lock_recovery::{LockRecovery, WriteRecovery};
use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, OnceLock};
use tokio::sync::RwLock;

use medulla_graph_core::graph::GraphCore;
use medulla_jobs::model::InputSnapshotHandle;
use medulla_jobs::store::{JobStore, SubmitSpec};
use medulla_types_contract::contract::Nonce;
use medulla_types_contract::schedule_machine::ScheduleEvent;
use medulla_work_types::jobs::JobKind;
use medulla_work_types::jobs::JobOp;
use medulla_work_types::jobs::SubmitJobSpec;

#[cfg(feature = "program-optimization")]
use medulla_modality::{OpaqueRef, PolicyEnvelope};
#[cfg(feature = "program-optimization")]
use medulla_program::ProgramRevisionIdentity;

use medulla_protocol_types::mutation_batch::MutationBatch;
use medulla_protocol_types_result_contract::support_04::Response;
use medulla_server_api::state::ServerState;
use medulla_server_api_knob_config::authority_context::VerifiedRequestContext;
use medulla_server_api_knob_config::carrier::CarrierAuthority;
/// The engine build that ran a job (CONCEPT:INT-P2-1 lineage): the engine release
/// version from `medulla-version`.
const CODE_VERSION: &str = medulla_version::VERSION;
/// Stable runtime/feature contract recorded in result reproducibility lineage.
const ENV_VERSION: &str = "eg-jobs-v1";
const MAX_JOB_INPUT_BYTES: usize = 16 * 1024 * 1024;
const MAX_JOB_INPUT_ITEMS: usize = 1_000_000;
#[cfg(feature = "raft")]
const JOB_PUBLICATION_PLAN_VERSION: u16 = 1;
#[cfg(feature = "raft")]
const MAX_JOB_PUBLICATION_PLAN_BYTES: usize = 16 * 1024 * 1024;

#[cfg(test)]
mod association_hash_tests;
mod core;
mod downtime_worker;
mod executor_loop;
mod executor_query_log;
#[cfg(test)]
mod graph_tests;
mod host_capabilities;
#[cfg(feature = "knowledge-batch")]
mod native_validation;
mod publication;
mod results_association;
#[cfg(feature = "program-optimization")]
mod results_program;
mod schedule_tick;
mod schedules;
pub use schedules::schedule_node_operation;
mod submit;
mod worker_publish;
mod worker_requests;
/// The tenant and actor of every downtime job.
const DOWNTIME_TENANT: &str = "__engine__";
const DOWNTIME_ACTOR: &str = "engine:downtime";
/// The capability a worker names to lease downtime work.
const DOWNTIME_CAPABILITY: &str = "downtime";

/// The tenant and actor of every downtime job.
/// The capability a worker names to lease downtime work.
pub use medulla_h_jobs_executor_quality::jobs::downtime_complete::downtime_output_result;
/// Jobs handler behaviour installed on the seam registry's `jobs` slot.
pub struct JobsSeam;
impl medulla_server_ops::api::ingest::JobsApi for JobsSeam {
    fn register_downtime_intents(&self, persist_dir: &Option<String>) -> Result<(), String> {
        let store = core::job_store(persist_dir.as_deref())?;
        for name in medulla_server_api::downtime::downtime_body_intents() {
            let intent = medulla_jobs::JobIntent::new(
                name,
                medulla_jobs::Trigger::Manual,
                medulla_jobs::JobPolicy {
                    tenant: DOWNTIME_TENANT.to_string(),
                    actor: DOWNTIME_ACTOR.to_string(),
                    purpose: format!("downtime work: {name}"),
                    priority: 0,
                    ..medulla_jobs::JobPolicy::default()
                },
            );
            store
                .register_intent(intent)
                .map_err(|error| job_refusal(&error))?;
        }
        Ok(())
    }

    fn enqueue_ingest_task(
        &self,
        persist_dir: &Option<String>,
        write: &medulla_server_ops::api::ingest::IngestTaskWrite<'_>,
    ) -> Result<bool, String> {
        let store = core::job_store(persist_dir.as_deref())?;
        let spec = medulla_jobs::TaskSubmit {
            tenant: write.tenant.to_string(),
            actor: write.actor.to_string(),
            tenant_capability: medulla_h_jobs_executor_quality::task_queue::tenant_capability(
                write.tenant,
            ),
            queue: write.queue.to_string(),
            kind: write.kind.to_string(),
            payload_ref: write.payload.to_string(),
            idempotency_key: write.task_id.to_string(),
            priority: medulla_work_types::task_queue::default_priority(),
            not_before_ms: 0,
            job_id: Some(write.task_id.to_string()),
            max_attempts: Some(u32::MAX),
        };
        let now_ms = medulla_kernel::kernel::dispatch_support::authoritative_now_ms() as i64;
        match store
            .submit_task(spec, now_ms)
            .map_err(|error| job_refusal(&error))?
        {
            medulla_jobs::TaskSubmitOutcome::Enqueued(_) => Ok(false),
            medulla_jobs::TaskSubmitOutcome::Duplicate => Ok(true),
        }
    }

    fn task_queue_dead_letters(
        &self,
        persist_dir: &Option<String>,
        tenant: &str,
        queue: &str,
    ) -> Result<u64, String> {
        let store = core::job_store(persist_dir.as_deref())?;
        store
            .task_queue_dead_letters(tenant, queue)
            .map_err(|error| job_refusal(&error))
    }

    fn task_pending(
        &self,
        persist_dir: &Option<String>,
        tenant: &str,
        task_id: &str,
    ) -> Result<bool, String> {
        let store = core::job_store(persist_dir.as_deref())?;
        match store.get(task_id) {
            Ok(job) => Ok(job.policy.tenant == tenant
                && matches!(job.state, medulla_jobs::JobState::Submitted { .. })),
            Err(medulla_jobs::JobError::NotFound(_)) => Ok(false),
            Err(error) => Err(job_refusal(&error)),
        }
    }

    fn task_queue_load(
        &self,
        persist_dir: &Option<String>,
        tenant: &str,
        queue: &str,
    ) -> Result<(u64, u64, Option<i64>), String> {
        let store = core::job_store(persist_dir.as_deref())?;
        let load = store
            .task_queue_load(tenant, queue)
            .map_err(|error| job_refusal(&error))?;
        Ok((load.queued, load.running, load.oldest_enqueued_at_ms))
    }

    fn intent_registered(
        &self,
        persist_dir: &Option<String>,
        intent: &str,
    ) -> Result<bool, String> {
        let store = core::job_store(persist_dir.as_deref())?;
        match store.get_intent(intent) {
            Ok(_) => Ok(true),
            Err(medulla_jobs::JobError::NotFound(_)) => Ok(false),
            Err(error) => Err(job_refusal(&error)),
        }
    }

    fn submit_downtime_job(
        &self,
        persist_dir: &Option<String>,
        request: &medulla_server_ops::api::ingest::DowntimeJobRequest,
    ) -> Result<String, String> {
        let store = core::job_store(persist_dir.as_deref())?;
        let key = format!("downtime:{}", request.idempotency_key);
        let owner = native_opaque_ref("downtime_job", &request.iri);
        if !store
            .claim_idempotency(&key, &owner)
            .map_err(|error| job_refusal(&error))?
        {
            return Err(format!(
                "CONFLICT: downtime selection {} was already submitted",
                request.idempotency_key
            ));
        }
        let spec = SubmitSpec {
            input_snapshot: InputSnapshotHandle::new("__commons__", 0)
                .with_dataset("", request.idempotency_key.clone()),
            policy: medulla_jobs::JobPolicy {
                tenant: DOWNTIME_TENANT.to_string(),
                actor: DOWNTIME_ACTOR.to_string(),
                purpose: format!("downtime work: {}", request.intent),
                // The background band, so a downtime job never outranks foreground work.
                priority: i32::from(request.priority.min(24)),
                quota_cpu_ms: Some(request.cpu_ms),
                resources: medulla_jobs::ResourceBudget {
                    cpu_ms: Some(request.cpu_ms),
                    memory_bytes: Some(request.memory_bytes),
                    ..medulla_jobs::ResourceBudget::default()
                },
                // Only a worker that asks for downtime work may lease it.
                placement: medulla_jobs::JobPlacement {
                    required_capabilities: vec![opaque_worker_capability(DOWNTIME_CAPABILITY)],
                    ..medulla_jobs::JobPlacement::default()
                },
                ..medulla_jobs::JobPolicy::default()
            },
            algo: medulla_jobs::AlgoVersion {
                family: format!("downtime.{}", request.intent),
                algorithm: request.intent.clone(),
                params_digest: native_opaque_ref("downtime_type", &request.iri),
                code_version: CODE_VERSION.to_string(),
                env_version: ENV_VERSION.to_string(),
            },
            input_payload: None,
            max_attempts: 1,
            backoff_ms: 0,
        };
        store
            .submit(spec)
            .map(|job| job.job_id)
            .map_err(|error| job_refusal(&error))
    }

    #[cfg(all(feature = "jobs", feature = "knowledge-batch"))]
    fn knowledge_stream_result(
        &self,
        persist_dir: &Option<String>,
        graph: &str,
        job_id: &str,
    ) -> Result<medulla_jobs::TypedJobResult, String> {
        core::knowledge_stream_result(persist_dir, graph, job_id).map(|(_job, result)| result)
    }
}

/// Jobs handler behaviour installed on the seam registry's `jobs` slot.
use core::{
    compile_job_batch, job_record, job_response, job_store, owned_job, parse_algorithm,
    reproducibility_manifest,
};
use executor_analytical::*;
#[cfg(feature = "jobs")]
use executor_claim::*;
use executor_loop::*;
#[cfg(feature = "program-optimization")]
use executor_program::*;
use executor_query_log::*;
use executor_usage_cluster::*;
use helpers::*;
#[cfg(feature = "knowledge-batch")]
use native_validation::*;
#[cfg(feature = "program-optimization")]
use program_validation::*;
#[cfg(feature = "raft")]
use publication::prepare_consensus_job_publication;
use publication::publish_staged_result;
#[cfg(feature = "raft")]
pub use publication::{
    apply_consensus_job_publication_commit, apply_consensus_job_publication_finalize,
    build_job_publication_commands, decode_prepared_job_publication,
    validate_job_publication_commit, PreparedJobPublication,
};
use results_association::*;
#[cfg(feature = "program-optimization")]
use results_program::*;
use submit::*;
use worker_publish::*;
use worker_requests::*;
use worker_validation::*;
/// Classify a job-store refusal: a lifecycle transition the job's state forbids
/// is a conflict, an unknown job is invalid input, and a store fault is internal.
pub(super) fn job_refusal(error: &medulla_jobs::JobError) -> String {
    // A machine refusal already names its own code: `TRANSITION_REFUSED: ...` (the response
    // envelope carries its four fields).
    if let medulla_jobs::JobError::TransitionRefused(refused) = error {
        return refused.to_string();
    }
    let code = match error {
        medulla_jobs::JobError::InvalidTransition { .. } => "CONFLICT",
        medulla_jobs::JobError::NotFound(_) => "INVALID_ARGUMENT",
        medulla_jobs::JobError::ClaimPaced => {
            medulla_types_contract::contract::ServerErrorCode::ClaimPaced.as_str()
        }
        medulla_jobs::JobError::PriorityOutOfRange(_) => {
            medulla_types_contract::contract::ServerErrorCode::PriorityOutOfRange.as_str()
        }
        // A lost optimistic-concurrency race is a retryable conflict, not a fault.
        medulla_jobs::JobError::Redb(message) if message.contains("WRITE_CONFLICT") => "CONFLICT",
        medulla_jobs::JobError::Redb(_) | medulla_jobs::JobError::Codec(_) => "INTERNAL",
        medulla_jobs::JobError::TransitionRefused(_) => unreachable!("handled above"),
    };
    format!("{code}: {error}")
}
/// The process's job store, for the `MutationOutbox` operator surface (X10).
pub(crate) async fn outbox_job_store(
    state: &Arc<RwLock<ServerState>>,
) -> Result<Arc<JobStore>, String> {
    resolve_job_store(state, 0)
        .await
        .map_err(|response| response.refusal_text().unwrap_or_default())
}
/// Handle `Method::AnalyticsJob { op }` (CONCEPT:INT-P2-1). Self-contained: resolves
/// its own `JobStore` + (for `Submit`/`Resume`) the target `GraphCore` off `state`,
/// so the dispatch shell can call this directly with no per-graph routing.
pub async fn handle(
    state: &Arc<RwLock<ServerState>>,
    req_id: u64,
    authority: &CarrierAuthority,
    attempt_nonce: Option<Nonce>,
    verified_worker_context: bool,
    verified_context: &VerifiedRequestContext,
    op: JobOp,
) -> Response {
    let caller = Some(authority.actor_scope());
    let store = match resolve_job_store(state, req_id).await {
        Ok(store) => store,
        Err(response) => return response,
    };

    let schedule_call = || schedules::ScheduleCall {
        state,
        req_id,
        authority,
        verified_context,
    };
    let response = match op {
        JobOp::Submit(spec) => {
            handle_submit_op(
                state,
                &store,
                req_id,
                (authority, verified_context),
                attempt_nonce,
                spec,
            )
            .await
        }
        JobOp::Status { job_id } => handle_status_op(&store, req_id, authority, &job_id),
        JobOp::Cancel { job_id } => {
            handle_cancel_op(&store, req_id, authority, attempt_nonce, job_id)
        }
        JobOp::Resume { job_id } => {
            handle_resume_op(state, &store, req_id, authority, attempt_nonce, job_id).await
        }
        JobOp::WorkerClaim {
            worker_instance,
            capabilities,
            lease_ms,
        } => {
            // The heavy capabilities of a remote claim come from the host its worker
            // registered on, never from the worker (MEDULLA-PLACEMENT-R004.3).
            let (declared, routing) = match host_capabilities::registered_host_declaration(
                state,
                verified_context.principal(),
                &worker_instance,
            )
            .await
            {
                Ok(declared) => declared,
                Err(error) => return Response::err(req_id, error),
            };
            handle_worker_claim(
                &store,
                req_id,
                caller,
                verified_worker_context,
                &worker_instance,
                capabilities,
                declared,
                &routing,
                lease_ms,
            )
        }
        JobOp::WorkerRenew {
            job_id,
            worker_instance,
            lease_epoch,
            lease_ms,
        } => handle_worker_renew(
            &store,
            WorkerRequestCtx {
                req_id,
                caller,
                verified_worker_context,
                worker_instance: &worker_instance,
            },
            &job_id,
            lease_epoch,
            lease_ms,
        ),
        JobOp::WorkerCheckpoint {
            job_id,
            worker_instance,
            lease_epoch,
            progress,
            label,
            state_ref,
        } => handle_worker_checkpoint(
            &store,
            WorkerRequestCtx {
                req_id,
                caller,
                verified_worker_context,
                worker_instance: &worker_instance,
            },
            &job_id,
            lease_epoch,
            progress,
            label,
            state_ref,
        ),
        JobOp::WorkerStage {
            job_id,
            worker_instance,
            lease_epoch,
            result,
        } => handle_worker_stage(
            &store,
            req_id,
            caller,
            verified_worker_context,
            &worker_instance,
            &job_id,
            lease_epoch,
            result,
        ),
        JobOp::WorkerPublish {
            job_id,
            worker_instance,
            lease_epoch,
        } => {
            handle_worker_publish(
                state,
                &store,
                WorkerRequestCtx {
                    req_id,
                    caller,
                    verified_worker_context,
                    worker_instance: &worker_instance,
                },
                &job_id,
                lease_epoch,
            )
            .await
        }
        JobOp::WorkerCancel {
            job_id,
            worker_instance,
            lease_epoch,
        } => handle_worker_cancel(
            &store,
            req_id,
            caller,
            verified_worker_context,
            &worker_instance,
            &job_id,
            lease_epoch,
        ),
        JobOp::ScheduleCreate {
            graph,
            name,
            spec,
            task_kind,
            max_run_s,
            max_tokens,
            period_s,
            exclusion_group,
            min_spacing_s,
        } => {
            let policy = schedules::PolicyInput {
                max_run_s,
                max_tokens,
                period_s,
                exclusion_group,
                min_spacing_s,
            };
            schedules::create(schedule_call(), graph, name, spec, task_kind, policy).await
        }
        JobOp::ScheduleGet { graph, name } => schedules::get(schedule_call(), graph, name).await,
        JobOp::ScheduleUpdate {
            graph,
            name,
            spec,
            task_kind,
            max_run_s,
            max_tokens,
            period_s,
            exclusion_group,
            min_spacing_s,
        } => {
            let policy = schedules::PolicyInput {
                max_run_s,
                max_tokens,
                period_s,
                exclusion_group,
                min_spacing_s,
            };
            schedules::update(schedule_call(), graph, name, spec, task_kind, policy).await
        }
        JobOp::SchedulePause { graph, name } => {
            schedules::set_state(schedule_call(), graph, name, ScheduleEvent::Pause).await
        }
        JobOp::ScheduleResume { graph, name } => {
            schedules::set_state(schedule_call(), graph, name, ScheduleEvent::Resume).await
        }
        JobOp::ScheduleDelete { graph, name } => {
            schedules::delete(schedule_call(), graph, name).await
        }
        JobOp::ScheduleList { graph } => schedules::list(schedule_call(), graph).await,
        JobOp::ScheduleTicks { graph, name, limit } => {
            schedules::ticks(schedule_call(), graph, name, limit).await
        }
        JobOp::ScheduleCalendar {
            graph,
            from_ms,
            to_ms,
        } => schedules::calendar(schedule_call(), graph, from_ms, to_ms).await,
        JobOp::WorkerFail {
            job_id,
            worker_instance,
            lease_epoch,
            reason_code,
        } => handle_worker_fail(
            &store,
            req_id,
            caller,
            verified_worker_context,
            &worker_instance,
            &job_id,
            lease_epoch,
            &reason_code,
        ),
    };
    refresh_job_metrics(&store);
    response
}
fn handle_status_op(
    store: &JobStore,
    req_id: u64,
    authority: &CarrierAuthority,
    job_id: &str,
) -> Response {
    match owned_job(store, authority, job_id) {
        Ok(job) => job_response::<
            medulla_protocol_types_result_contract::result_contract::coordination::JobStatus,
        >(req_id, &job),
        Err(error) => Response::err(req_id, error),
    }
}
async fn resolve_core_ref(
    state: &Arc<RwLock<ServerState>>,
    graph_ref: &str,
) -> Option<(
    String,
    medulla_protocol_types_result_contract::support_04::GraphType,
    Arc<GraphCore>,
)> {
    let s = state.read().await;
    resolve_opaque_graph_ref(&s.registry, graph_ref)
}
/// Process-wide `native_opaque_ref("graph", name) -> name` reverse index for
/// [`resolve_opaque_graph_ref`]. A small accessor (rather than an inline
/// function-local `static`, the pattern this file's own `job_store` and
/// `query.rs`'s `TENSOR_STORE` otherwise use) so the architecture test in
/// `jobs_read_rls_architecture.rs`/`resolve_core_ref_tests` below can exercise
/// cache-hit, cache-miss, and stale/poisoned-entry self-healing directly.
fn opaque_graph_ref_index() -> &'static std::sync::RwLock<HashMap<String, String>> {
    static INDEX: OnceLock<std::sync::RwLock<HashMap<String, String>>> = OnceLock::new();
    INDEX.get_or_init(|| std::sync::RwLock::new(HashMap::new()))
}
/// [`resolve_core_ref`]'s actual lookup, decoupled from `ServerState`/
/// `tokio::sync::RwLock` so it is directly unit-testable against a bare
/// `GraphRegistry`.
///
/// This used to be a straight `all_entries().into_iter().find(...)` — an
/// O(resident-graphs) SHA-256 digest + string-compare on EVERY call — and sits
/// on the job-publication hot path (`prepare_consensus_job_publication`/
/// `publish_staged_result` each call it once per completed job under the
/// `raft` cluster tier), so cost scaled with (jobs completed) x (resident
/// graphs). A cache HIT below costs one read-lock + one hashmap get + one
/// direct-by-name `registry.get` (already O(1)) — no hashing, no scan.
///
/// A cache MISS (the first-ever lookup for this digest, or a stale hit whose
/// cached name the live registry no longer backs with a matching digest)
/// falls back to the original full scan — unchanged worst-case cost — but
/// that scan now populates the index for EVERY entry it visits, not just the
/// match, so any of those OTHER resident graphs' next lookup is also O(1)
/// instead of paying its own O(n) scan later.
///
/// Correctness never depends on the cache being fresh: the entry returned
/// always comes from a LIVE `registry.get(&name)` call, and its digest is
/// re-verified against `graph_ref` before use, cache-hit or not — so a stale,
/// deleted, renamed, or even directly-poisoned cache entry can only ever cost
/// a wasted rescan, never resolve to the wrong graph (see
/// `resolve_core_ref_tests::a_poisoned_cache_entry_can_only_waste_a_rescan_never_resolve_the_wrong_graph`
/// and `..._a_deleted_graphs_stale_cache_entry_resolves_to_none_not_a_wrong_graph`).
fn resolve_opaque_graph_ref(
    registry: &medulla_core::registry::GraphRegistry,
    graph_ref: &str,
) -> Option<(
    String,
    medulla_protocol_types_result_contract::support_04::GraphType,
    Arc<GraphCore>,
)> {
    let index = opaque_graph_ref_index();

    let cached_name = index
        .lock_recovering("opaque graph-ref cache")
        .get(graph_ref)
        .cloned();
    if let Some(name) = cached_name {
        if let Some(entry) = registry.get(&name) {
            if native_opaque_ref("graph", &entry.name) == graph_ref {
                return Some((entry.name.clone(), entry.graph_type, entry.core.clone()));
            }
        }
        // Stale: the live registry disagrees with the cached digest (the
        // graph was deleted, or the cache entry was never trustworthy in the
        // first place) — fall through to the authoritative rescan rather than
        // returning `None` or the stale name outright.
    }

    let entries = registry.all_entries();
    let mut fresh = HashMap::with_capacity(entries.len());
    let mut found = None;
    for entry in entries {
        let opaque = native_opaque_ref("graph", &entry.name);
        if opaque == graph_ref {
            found = Some((entry.name.clone(), entry.graph_type, entry.core.clone()));
        }
        fresh.insert(opaque, entry.name.clone());
    }
    *index.write_recovering("opaque graph-ref cache") = fresh;
    found
}

/// Classify a job-store refusal: a lifecycle transition the job's state forbids
/// is a conflict, an unknown job is invalid input, and a store fault is internal.

/// The process's job store, for the `MutationOutbox` operator surface (X10).

/// Handle `Method::AnalyticsJob { op }` (CONCEPT:INT-P2-1). Self-contained: resolves
/// its own `JobStore` + (for `Submit`/`Resume`) the target `GraphCore` off `state`,
/// so the dispatch shell can call this directly with no per-graph routing.

/// Process-wide `native_opaque_ref("graph", name) -> name` reverse index for
/// [`resolve_opaque_graph_ref`]. A small accessor (rather than an inline
/// function-local `static`, the pattern this file's own `job_store` and
/// `query.rs`'s `TENSOR_STORE` otherwise use) so the architecture test in
/// `jobs_read_rls_architecture.rs`/`resolve_core_ref_tests` below can exercise
/// cache-hit, cache-miss, and stale/poisoned-entry self-healing directly.

/// [`resolve_core_ref`]'s actual lookup, decoupled from `ServerState`/
/// `tokio::sync::RwLock` so it is directly unit-testable against a bare
/// `GraphRegistry`.
///
/// This used to be a straight `all_entries().into_iter().find(...)` — an
/// O(resident-graphs) SHA-256 digest + string-compare on EVERY call — and sits
/// on the job-publication hot path (`prepare_consensus_job_publication`/
/// `publish_staged_result` each call it once per completed job under the
/// `raft` cluster tier), so cost scaled with (jobs completed) x (resident
/// graphs). A cache HIT below costs one read-lock + one hashmap get + one
/// direct-by-name `registry.get` (already O(1)) — no hashing, no scan.
///
/// A cache MISS (the first-ever lookup for this digest, or a stale hit whose
/// cached name the live registry no longer backs with a matching digest)
/// falls back to the original full scan — unchanged worst-case cost — but
/// that scan now populates the index for EVERY entry it visits, not just the
/// match, so any of those OTHER resident graphs' next lookup is also O(1)
/// instead of paying its own O(n) scan later.
///
/// Correctness never depends on the cache being fresh: the entry returned
/// always comes from a LIVE `registry.get(&name)` call, and its digest is
/// re-verified against `graph_ref` before use, cache-hit or not — so a stale,
/// deleted, renamed, or even directly-poisoned cache entry can only ever cost
/// a wasted rescan, never resolve to the wrong graph (see
/// `resolve_core_ref_tests::a_poisoned_cache_entry_can_only_waste_a_rescan_never_resolve_the_wrong_graph`
/// and `..._a_deleted_graphs_stale_cache_entry_resolves_to_none_not_a_wrong_graph`).

#[cfg(test)]
#[path = "jobs_read_rls_architecture.rs"]
mod jobs_read_rls_architecture;
/// L-RLS-2 (§9 #10 next-level-analysis): does executing `kind` read graph
/// node/edge property data server-side, and therefore need its `GraphCore`
/// routed through [`GraphReadAuthority::project_core`]/`filter_view`
/// (`medulla_server::access`, backed by
/// `crates/medulla-core/src/isolation.rs::can_see_row`) before anything downstream
/// inspects a row?
///
/// Exhaustive match, deliberately NO wildcard arm: a new `JobKind` variant
/// that isn't given an arm here is a compile error (`E0004`), so a future
/// graph-reading job kind cannot silently ship without an explicit decision.
///
/// Both current kinds read ZERO graph node/edge data server-side:
/// - `MineAssociate` mines only the `transactions` the CALLER supplied inline
///   in the request — each item is opaque-ref-hashed under the caller's own
///   `owner_scope` before it ever reaches durable storage (see this file's
///   `handle_submit`, the `JobKind::MineAssociate` arm).
/// - `ProgramOptimize` submits an `OptimizationRequest` (its only row read is the
///   projected `:Score` read of `score_source::program_score_rows`, which this
///   classification does not govern); the actual
///   optimization work is claimed and executed later by a remote worker under
///   its OWN independently authenticated session (see the module doc's
///   "Distributed execution contract") — this handler never reads graph rows
///   on that worker's behalf.
///
/// `handle_submit` calls this BEFORE it does anything else with `kind`, and
/// fails closed (an error response, not a debug-only assert) if a future
/// variant is marked `true` here without also being wired through
/// `project_core` — see that call site.
fn reads_graph_rows_server_side(kind: &JobKind) -> bool {
    match kind {
        JobKind::MineAssociate { .. } => false,
        // `jobs` always compiles the variant in; built or refused, it reads
        // no rows.
        JobKind::ProgramOptimize { .. } => false,
        // The dataset is read from the tenant's own table store by the worker.
        JobKind::DatasetProfile { .. } => false,
        // Submit reads no row. The worker reads the tenant's QualityRule nodes, a SQL
        // target from the tenant's table store, and a shape target only through the
        // job actor's row-level view (`executor_quality::ActorRows`).
        JobKind::QualityEvaluate { .. } => false,
        // The log is read from the attached source by the worker, never from graph rows.
        JobKind::SourceQueryLogIngest { .. } => false,
        // Reads the usage series of the caller's tenant and graph and the bindings the caller
        // supplied; never graph rows.
        JobKind::UsageCluster { .. } => false,
        // Submit reads no row. The worker reads rows only through the job actor's
        // row-level view (`executor_quality::ActorRows`).
        JobKind::AnalyticalQuery { .. } => false,
    }
}
async fn handle_submit(
    state: &Arc<RwLock<ServerState>>,
    store: &Arc<JobStore>,
    req_id: u64,
    caller: (&CarrierAuthority, &VerifiedRequestContext),
    spec: SubmitJobSpec,
    batch: MutationBatch,
    committed_at_ms: u64,
) -> Response {
    let (authority, verified) = caller;
    let core = match resolve_submit_graph_core(state, req_id, authority, &spec.graph).await {
        Ok(core) => core,
        Err(response) => return response,
    };
    // L-RLS-2 (§9 #10 next-level-analysis): fail closed, not merely document,
    // if a future JobKind is classified as graph-row-reading. No shipped kind
    // reaches this branch today (see `reads_graph_rows_server_side`'s own
    // exhaustive match); a kind that DOES need row data must be wired through
    // `GraphReadAuthority::project_core` before this point, then this function
    // updated to return `true` for it — never the reverse order.
    //
    // `kind` is cloned here (rather than borrowed as `&spec.kind`) solely so
    // this guard's own source text names a bare `kind` local: the
    // `jobs_read_rls_architecture` textual architecture test scans this
    // function's source for the literal `reads_graph_rows_server_side(&kind)`
    // call to prove the fail-closed check runs before `kind` is otherwise
    // used. `spec` (including its own `kind` field) is still passed on to
    // `finalize_submit` unchanged below; this is a one-time, bounded-size
    // clone per Submit call, not a hot-path cost.
    let kind = spec.kind.clone();
    if reads_graph_rows_server_side(&kind) {
        return Response::err(
            req_id,
            "INTERNAL: this JobKind is classified as reading graph rows server-side, \
             but handle_submit has no per-row RLS projection wired for it yet",
        );
    }
    if submit_placement_invalid(
        &spec.worker_pool,
        &spec.worker_region,
        &spec.required_capabilities,
    ) {
        return Response::err(
            req_id,
            "INVALID_ARGUMENT: analytics job placement constraints are invalid",
        );
    }
    // MEDULLA-UNIFIED-DATA-PLANE-R761.4: a profile of a dataset outside the caller's tenant,
    // or of a source that takes neither a pushed aggregate nor a sample, refuses here, before
    // a job exists. A name that is not a plain identifier keeps its own refusal below.
    if let JobKind::DatasetProfile { dataset, .. } = &kind {
        if submit::plain_identifier(dataset) {
            if let Err(refusal) = check_profile_submit(state, authority, dataset).await {
                return Response::err(req_id, refusal.to_string());
            }
        }
    }
    // The immutable input-snapshot handle is stamped by the SERVER from the live
    // graph's OCC version, never accepted from the caller (CONCEPT:INT-P2-1: a
    // client cannot forge which graph-version a job ran against).
    let snapshot_version = core.version();
    // A program optimization request that names a score source reads the
    // caller's visible `:Score` rows here, through the row-level-security
    // projection, before the kind is governed (MEDULLA-DECISION-ENGINE-R813.3).
    #[cfg(feature = "program-optimization")]
    let score_rows = match score_source::program_score_rows(state, req_id, verified, &kind).await {
        Ok(rows) => rows,
        Err(response) => return response,
    };
    #[cfg(not(feature = "program-optimization"))]
    let score_rows: Option<medulla_program::corpus::StoredScoreSet> = {
        let _ = verified;
        None
    };
    finalize_submit(
        store,
        req_id,
        authority,
        batch,
        committed_at_ms,
        snapshot_version,
        (spec, score_rows),
    )
    .await
}
#[cfg(feature = "program-optimization")]
fn staged_program_promotion(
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
/// What a governed submit binds besides its kind: the admitting policy, the
/// declared purpose, and the worker capabilities the job requires (a job kind
/// that needs more capabilities adds them here).
pub struct JobGovernance<'a> {
    pub policy_fingerprint: &'a str,
    pub purpose: &'a str,
    /// The caller's visible `:Score` rows, read server-side when a program
    /// optimization request names a score source (MEDULLA-DECISION-ENGINE-R813.3).
    pub score_rows: Option<&'a medulla_program::corpus::StoredScoreSet>,
    pub required_capabilities: &'a mut Vec<String>,
}
pub fn govern_job_kind(
    authority: &CarrierAuthority,
    req_id: u64,
    kind: JobKind,
    governance: JobGovernance<'_>,
) -> Result<(JobKind, String, String, serde_json::Value), Box<Response>> {
    match kind {
        JobKind::MineAssociate {
            transactions,
            min_support,
            min_confidence,
            algorithm,
        } => submit_job_mine_associate(
            authority,
            req_id,
            transactions,
            min_support,
            min_confidence,
            algorithm,
        ),
        JobKind::DatasetProfile {
            dataset, columns, ..
        } => submit_job_profile(authority, req_id, dataset, columns),
        JobKind::QualityEvaluate { target, .. } => submit_job_quality(authority, req_id, target),
        JobKind::SourceQueryLogIngest { source, .. } => {
            submit_job_source_query_log(authority, req_id, source)
        }
        JobKind::UsageCluster { term_bindings, .. } => {
            submit_job_usage_cluster(authority, req_id, term_bindings)
        }
        JobKind::AnalyticalQuery { query, .. } => submit_job_analytical(authority, req_id, query),
        #[cfg(feature = "program-optimization")]
        JobKind::ProgramOptimize {
            request_msgpack, ..
        } => submit_job_program_optimize(
            authority,
            req_id,
            governance.policy_fingerprint,
            governance.purpose,
            request_msgpack,
            governance.score_rows,
            governance.required_capabilities,
        ),
        // `jobs` always compiles the variant in; without this crate's
        // handler it is refused instead of submitted.
        #[cfg(not(feature = "program-optimization"))]
        JobKind::ProgramOptimize { .. } => {
            // Nothing to bind: the refusal leaves the capabilities untouched.
            let JobGovernance { .. } = governance;
            Err(Box::new(Response::err(
                req_id,
                "INVALID_ARGUMENT: program optimization jobs are not built into this server",
            )))
        }
    }
}
/// The rest of a Submit, once the target graph/access and placement
/// constraints have checked out: govern the job kind, encode/hash the input,
/// build the durable SubmitSpec, and apply the batch.
async fn finalize_submit(
    store: &Arc<JobStore>,
    req_id: u64,
    authority: &CarrierAuthority,
    batch: MutationBatch,
    committed_at_ms: u64,
    snapshot_version: u64,
    (spec, score_rows): (
        SubmitJobSpec,
        Option<medulla_program::corpus::StoredScoreSet>,
    ),
) -> Response {
    let mut spec = spec;
    // The policy this job was admitted under. The envelope carries the real
    // revision, which is also inside the stable replay identity.
    let policy_fingerprint = batch
        .envelope
        .operation()
        .map(|operation| operation.authority.policy_revision.as_str().to_string())
        .unwrap_or_else(|| "policy:unversioned".to_string());
    let (governed_kind, algorithm_family, algorithm, params) = match govern_job_kind(
        authority,
        req_id,
        spec.kind.clone(),
        JobGovernance {
            policy_fingerprint: &policy_fingerprint,
            purpose: &spec.purpose,
            score_rows: score_rows.as_ref(),
            required_capabilities: &mut spec.required_capabilities,
        },
    ) {
        Ok(value) => value,
        Err(response) => return *response,
    };
    let input_payload = match encode_job_input(&governed_kind, req_id) {
        Ok(payload) => payload,
        Err(response) => return *response,
    };
    use sha2::{Digest, Sha256};
    let input_digest = hex::encode(Sha256::digest(&input_payload));
    let input_snapshot =
        InputSnapshotHandle::new(native_opaque_ref("graph", &spec.graph), snapshot_version)
            .with_dataset(format!("eg:job_input:{input_digest}"), input_digest.clone());
    let params_digest = medulla_jobs::digest_params(&serde_json::json!({
        "params": params,
        "input_content_digest": input_digest,
    }));
    let submit_spec = build_submit_spec(
        authority,
        SubmitBuild {
            spec,
            input_snapshot,
            algorithm_family,
            algorithm,
            params_digest,
            input_payload,
            policy_fingerprint,
        },
    );
    finish_job_submit(store, req_id, submit_spec, &batch, committed_at_ms)
}
/// Encode a submit's governed `JobKind` as the durable input payload.
fn encode_job_input(governed_kind: &JobKind, req_id: u64) -> Result<Vec<u8>, Box<Response>> {
    rmp_serde::to_vec_named(governed_kind).map_err(|error| {
        Box::new(Response::err(
            req_id,
            format!("job input encoding failed: {error}"),
        ))
    })
}
/// Apply the durably-compiled submit batch and respond with the resulting job.
fn finish_job_submit(
    store: &Arc<JobStore>,
    req_id: u64,
    submit_spec: SubmitSpec,
    batch: &MutationBatch,
    committed_at_ms: u64,
) -> Response {
    match store.submit_batch(submit_spec, batch, committed_at_ms) {
        Ok((job, _replayed)) => job_response::<
            medulla_protocol_types_result_contract::result_contract::coordination::JobSubmit,
        >(req_id, &job),
        Err(e) => Response::err(req_id, job_refusal(&e)),
    }
}
async fn handle_resume(
    state: &Arc<RwLock<ServerState>>,
    store: &Arc<JobStore>,
    req_id: u64,
    job_id: &str,
    batch: MutationBatch,
    committed_at_ms: u64,
) -> Response {
    let (job, replayed) = match store.resume_batch(job_id, &batch, committed_at_ms) {
        Ok(value) => value,
        Err(e) => return Response::err(req_id, job_refusal(&e)),
    };

    let _ = (state, store);
    let _replayed = replayed;

    job_response::<medulla_protocol_types_result_contract::result_contract::coordination::JobResume>(
        req_id, &job,
    )
}
/// One downtime job as a read of a selection shows it (MEDULLA-DURABLE-KERNEL-R101.5 4a):
/// its state, attempts, checkpoint stage, lease and CPU use. `None` when the job store or the
/// job is absent.
pub fn observe_downtime_job(
    persist_dir: Option<&str>,
    job_id: &str,
) -> Option<medulla_work_types_orchestration::downtime::DowntimeJobObservation> {
    use medulla_jobs::model::JobState;
    use medulla_work_types_orchestration::downtime::{DowntimeJobObservation, DowntimeJobState};

    let store = core::job_store(persist_dir).ok()?;
    let job = store.get(job_id).ok()?;
    let (state, has_lease, checkpoint) = match &job.state {
        JobState::Submitted { checkpoint } => {
            (DowntimeJobState::Submitted, false, checkpoint.as_ref())
        }
        JobState::Running { checkpoint, .. } => (DowntimeJobState::Running, true, Some(checkpoint)),
        JobState::Publishing { checkpoint, .. } => {
            (DowntimeJobState::Publishing, true, Some(checkpoint))
        }
        JobState::CancelRequested { checkpoint, .. } => {
            (DowntimeJobState::CancelRequested, true, Some(checkpoint))
        }
        JobState::Backoff { checkpoint, .. } => {
            (DowntimeJobState::Backoff, false, checkpoint.as_ref())
        }
        JobState::Succeeded { checkpoint, .. } => {
            (DowntimeJobState::Succeeded, false, Some(checkpoint))
        }
        JobState::Failed { checkpoint, .. } => {
            (DowntimeJobState::Failed, false, checkpoint.as_ref())
        }
        JobState::Cancelled { checkpoint } => {
            (DowntimeJobState::Cancelled, false, checkpoint.as_ref())
        }
    };
    Some(DowntimeJobObservation {
        state,
        attempts_made: job.retry.attempts_made,
        checkpoint_stage: checkpoint.map(|checkpoint| checkpoint.label.clone()),
        has_checkpoint: checkpoint.is_some(),
        has_lease,
        cpu_ms: job
            .output
            .as_ref()
            .and_then(|output| output.usage.as_ref())
            .map(|usage| usage.cpu_ms),
    })
}
#[cfg(test)]
mod read_rls_tests {
    use super::*;

    /// Locks in TODAY's classification for both currently-shipped kinds, so a
    /// future change that flips one to graph-row-reading is a visible,
    /// intentional diff here — not just a silent behavior change caught only
    /// by `reads_graph_rows_server_side`'s own compile-time exhaustiveness.
    #[test]
    fn no_shipped_job_kind_reads_graph_rows_server_side_today() {
        assert!(!reads_graph_rows_server_side(&JobKind::MineAssociate {
            transactions: vec![],
            min_support: 0.1,
            min_confidence: 0.5,
            algorithm: "fpgrowth".to_string(),
        }));
        assert!(!reads_graph_rows_server_side(&JobKind::ProgramOptimize {
            request_msgpack: Vec::new(),
            agent: String::new(),
        }));
    }
}
