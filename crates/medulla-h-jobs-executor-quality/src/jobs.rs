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
// MEDULLA-CONTRACT-R076.3 (row-25 missing-import merge): the routed root's use
// block. VerifiedRequestContext lives in medulla-server-api-knob-config::
// authority_context and CarrierAuthority in ::carrier since the row-19 split.
use medulla_kernel::lock_recovery::{LockRecovery, WriteRecovery};
use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, OnceLock};
use tokio::sync::RwLock;

use medulla_graph_core::graph::GraphCore;
use medulla_jobs::store::JobStore;
#[cfg(feature = "program-optimization")]
use medulla_work_types::jobs::JobKind;

use medulla_server_api::state::ServerState;
use medulla_server_api_knob_config::carrier::CarrierAuthority;
const MAX_JOB_INPUT_BYTES: usize = 16 * 1024 * 1024;
const MAX_JOB_INPUT_ITEMS: usize = 1_000_000;
mod data_plane_write;
mod dataset_profile;
pub mod downtime_complete;
mod executor_analytical;
pub mod executor_claim;
mod executor_dispatch;
pub mod executor_profile;
#[cfg(feature = "program-optimization")]
mod executor_program;
mod executor_quality;
mod executor_query_log;
mod executor_usage_cluster;
pub mod helpers;
pub mod job_authority;
#[cfg(feature = "knowledge-batch")]
pub mod native_validation;
pub mod prelude_std;
pub mod publication;
pub mod sensitive_claims;
// The program-optimization handler, its result governance and its typed
// results are built only behind program optimization.
#[cfg(feature = "program-optimization")]
pub mod program_validation;
pub mod results_association;
#[cfg(feature = "program-optimization")]
pub mod results_program;
#[cfg(feature = "program-optimization")]
pub mod score_source;
pub mod worker_validation;
pub use downtime_complete::downtime_output_result;

use executor_analytical::*;
#[cfg(feature = "jobs")]
use executor_claim::*;
use executor_dispatch::*;
use executor_profile::{execute_profile_claim, ProfileTarget};
#[cfg(feature = "program-optimization")]
use executor_program::*;
use executor_quality::{execute_quality_claim, QualityTarget};
use executor_query_log::*;
use executor_usage_cluster::*;
use helpers::*;
#[cfg(feature = "knowledge-batch")]
use native_validation::*;
#[cfg(feature = "program-optimization")]
use program_validation::*;
use publication::*;
use results_association::*;
#[cfg(feature = "program-optimization")]
use results_program::*;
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

/// The process's job-store projection, mirrored from the parent plane's
/// `core::job_store`: a served process must have the configured persistence
/// root; there is no process-temp scheduler authority that can disappear or
/// diverge during coordinator failover. The store slot lives in
/// `medulla-jobs`, so the parent plane's first opener and this crate's later
/// callers share the one `jobs.redb`.
fn job_store(persist_dir: Option<&str>) -> Result<Arc<JobStore>, String> {
    let persist_path = persist_dir
        .filter(|value| !value.is_empty())
        .map(std::path::Path::new)
        .ok_or_else(|| {
            "analytics jobs require a configured durable persistence directory".to_string()
        })?;
    medulla_jobs::store::process_job_store(persist_path, || open_job_store(persist_path))
}

/// Say in the log how many unfinished jobs will end as failed because they carry no authority
/// record. Both openers of the job store call it, before any worker claims a job.
pub fn report_jobs_without_authority(store: &JobStore) {
    match store.unfinished_without_authority() {
        Ok(0) => {}
        Ok(jobs) => tracing::warn!(
            jobs,
            "unfinished jobs of an earlier release carry no authority record; each ends as \
             failed with JOB_AUTHORITY_REVOKED and must be submitted again"
        ),
        Err(error) => tracing::warn!(%error, "the unfinished jobs could not be counted"),
    }
}

fn open_job_store(persist_path: &std::path::Path) -> Result<Arc<JobStore>, String> {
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
        report_jobs_without_authority(&store);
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

/// The process's job store, for the `MutationOutbox` operator surface (X10).
/// The parent plane's resolver additionally starts the colocated worker pool
/// when not clustered; this crate's consumers are read-only operator surfaces,
/// so only the store resolution is mirrored here.
pub(crate) async fn outbox_job_store(
    state: &Arc<RwLock<ServerState>>,
) -> Result<Arc<JobStore>, String> {
    let persist_dir = {
        let current = state.read().await;
        current.persist_dir.clone()
    };
    job_store(persist_dir.as_deref())
}

async fn resolve_core_ref(
    state: &Arc<RwLock<ServerState>>,
    graph_ref: &str,
) -> Option<(
    String,
    medulla_protocol_types_result_contract::support_04::GraphType,
    Arc<GraphCore>,
)> {
    {
        let s = state.read().await;
        if let Some(found) = resolve_opaque_graph_ref(&s.registry, graph_ref) {
            return Some(found);
        }
    }
    // No graph in memory has this digest: look among the graphs that are not, and open it.
    let name = {
        let s = state.read().await;
        s.registry
            .list()
            .into_iter()
            .map(|(name, _)| name)
            .find(|name| native_opaque_ref("graph", name) == graph_ref)?
    };
    let _open = medulla_server_api::api::reentry::open_graphs(state, vec![name])
        .await
        .ok()?;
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
        if opaque == graph_ref && registry.get(&entry.name).is_some() {
            found = Some((entry.name.clone(), entry.graph_type, entry.core.clone()));
        }
        fresh.insert(opaque, entry.name.clone());
    }
    *index.write_recovering("opaque graph-ref cache") = fresh;
    found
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

    let store = job_store(persist_dir).ok()?;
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
