//! The engine's own semantic index stage worker (MEDULLA-FEDERATED-QUERY-R756).
//!
//! A deployed engine indexes graph-sourced bindings without an external worker: a commit that
//! writes a bound node leaves a source-dirty intent in the graph's outbox and wakes this task.
//! One pass reads the targets (R756.6), admits the wakeups into each binding (S1 admission),
//! claims the stage leases of the binding's queue classes in outbox order, completes S1 through
//! the same adapter an external worker reaches and S2 to S5 through the engine's stage builders
//! (R756.2), and hands a finished generation to the engine's S6 worker. The wire operations stay
//! exactly as they are for external workers; the engine worker is one more consumer under the
//! same lease fence (R756.7).

#![cfg(all(feature = "redb", feature = "ann-redb", feature = "query"))]

mod phase;
mod targets;

pub use phase::{WorkerEvent, WorkerPhase, WorkerPhaseError};
pub use targets::{read_targets, Target, TargetBinding};

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use medulla_ann_codes::semantic_index_service::{
    EngineStageArtifact, EngineStageInput, SemanticIndexService,
};
use medulla_h_retrieve::semantic_index_runtime::graph_source::{
    graph_source_entity_id, GraphSourceSnapshot,
};
use medulla_h_retrieve::semantic_index_runtime::{
    existing_semantic_service, semantic_cursor_secret, AuthorizedSqlSourceReadPort,
    SemanticIndexServerAdapter, SqlSourceStageCompletion,
};
use medulla_index_types::semantic_index::{
    SemanticBinding, SemanticBindingState, SemanticDigest, SemanticQueueClass, SemanticStage,
    SemanticStageIntent, SemanticStageOutcome, SemanticStageReceipt, SemanticStageTransition,
    SEMANTIC_SOURCE_DIRTY_TOPIC,
};
use medulla_kernel::metrics::semantic_worker::add_in_flight;
use medulla_mutation_types::mutation_scope::MutationOutboxLease;
use medulla_server_api::authority_context::VerifiedRequestContext;
use medulla_server_api::carrier::CarrierAuthority;
use medulla_server_api::knob_config::knobs;
use medulla_server_api::state::{SemanticWake, ServerState};
use medulla_transaction::OutboxClaimBudget;
use sha2::{Digest, Sha256};
use tokio::sync::{RwLock, Semaphore};

type SharedState = Arc<RwLock<ServerState>>;

/// The engine consumer of the stage queues; each queue class is its own consumer
/// `<worker>#<class>` (MEDULLA-FEDERATED-QUERY-R756.7).
pub const WORKER: &str = "service:engine-semantic-index";
/// The engine consumer of the source-dirty wakeups of a graph (MEDULLA-FEDERATED-QUERY-R756.4).
pub const ENGINE_SEMANTIC_DIRTY_CONSUMER: &str = "engine-semantic-dirty";
/// The service actor the worker acts as.
pub const SERVICE_ACTOR: &str = "engine:semantic-index";

/// How long an idle worker waits between heartbeats. It does no work at the end of the wait.
const IDLE_BEAT: Duration = Duration::from_secs(30);

const SEMANTIC_STAGE_CLASSES: [SemanticQueueClass; 3] = [
    SemanticQueueClass::Fast,
    SemanticQueueClass::Medium,
    SemanticQueueClass::SlowHeavy,
];

const NO_EMBEDDER: &str = "SEMANTIC_WORKER_NO_EMBEDDER";
const SOURCE_STALE: &str = "SEMANTIC_WORKER_SOURCE_STALE";
const LEASE_LOST: &str = "SEMANTIC_WORKER_LEASE_LOST";
const STAGE_FAILED: &str = "SEMANTIC_WORKER_STAGE_FAILED";
const STAGE_TIMEOUT: &str = "SEMANTIC_WORKER_STAGE_TIMEOUT";
const BACKPRESSURE: &str = "SEMANTIC_WORKER_BACKPRESSURE";

/// Start the worker as the registered task `semantic-stage-worker`, or start nothing when
/// `semantic_worker.enabled` is false (MEDULLA-FEDERATED-QUERY-R756.3).
pub fn spawn(state: SharedState) {
    if !knobs().semantic_worker_enabled {
        tracing::info!("the semantic stage worker is disabled (semantic_worker.enabled=false)");
        return;
    }
    medulla_observe::spawn::spawn(
        medulla_observe::registry::tasks::TaskSpec {
            name: "semantic-stage-worker".to_string(),
            owner: "server".to_string(),
            kind: medulla_observe::registry::tasks::TaskKind::Maintenance,
        },
        run_loop(state),
    );
}

/// One pass per wake. The wake holds one permit, so a burst of commits is one pass; there is no
/// poll interval. The one timer is the deadline wake that reaches a lease a dead process held.
async fn run_loop(state: SharedState) {
    let (wake, persist_dir) = {
        let current = state.read().await;
        (current.semantic_wake.clone(), current.persist_dir.clone())
    };
    if persist_dir.is_none() {
        tracing::error!(
            code = STAGE_FAILED,
            "the semantic stage worker has no persistence root"
        );
        return;
    }
    // Event four of R756.4: a lease a previous process left is claimed at boot.
    wake.signal();
    let mut phase = WorkerPhase::Idle;
    let mut deadline: Option<tokio::time::Instant> = None;
    loop {
        wait_for_wake(&wake, deadline.take()).await;
        let pass = run_pass(&state, &wake).await;
        match advance(phase, &pass.events) {
            Ok(settled) => phase = settled,
            Err(error) => {
                tracing::error!(%error, "the semantic stage worker left its phase machine");
                phase = WorkerPhase::Idle;
            }
        }
        if pass.inflight > 0 {
            deadline = Some(
                tokio::time::Instant::now()
                    + Duration::from_millis(knobs().semantic_worker_lease_ms),
            );
        }
        // Let other tasks run before the next pass.
        tokio::task::yield_now().await;
    }
}

/// Wait for the wake, the deadline wake or neither; an idle beat keeps the stall watchdog quiet.
async fn wait_for_wake(wake: &SemanticWake, deadline: Option<tokio::time::Instant>) {
    loop {
        let timer = async {
            match deadline {
                Some(at) => tokio::time::sleep_until(at).await,
                None => std::future::pending::<()>().await,
            }
        };
        tokio::select! {
            () = wake.notified() => return,
            () = timer => return,
            () = medulla_observe::spawn::idle(IDLE_BEAT) => {}
        }
    }
}

/// Drive the phase machine through `events`: a pass is one wake, then each lease's claim and
/// outcome, then the drain that hands off and returns to idle.
fn advance(
    mut phase: WorkerPhase,
    events: &[WorkerEvent],
) -> Result<WorkerPhase, WorkerPhaseError> {
    phase = phase.next(WorkerEvent::Woken)?;
    for event in events {
        phase = phase.next(*event)?;
    }
    phase = phase.next(WorkerEvent::Drained)?;
    phase.next(WorkerEvent::Drained)
}

/// What one pass did.
#[derive(Default)]
struct PassReport {
    /// The phase events of every lease, in order.
    events: Vec<WorkerEvent>,
    /// Leases the worker's own consumers still held after the pass.
    inflight: u64,
}

async fn run_pass(state: &SharedState, wake: &SemanticWake) -> PassReport {
    let config = knobs();
    let served_tenant = served_tenant_scope(state).await;
    let (targets, foreign) = {
        let current = state.read().await;
        match targets::read_targets(&current, served_tenant.as_deref()) {
            Ok(read) => read,
            Err(error) => {
                tracing::warn!(code = STAGE_FAILED, %error, "the semantic worker could not read its targets");
                return PassReport::default();
            }
        }
    };
    for row in &foreign {
        refuse(STAGE_FAILED, &row.binding_id, "tenant_foreign");
    }
    let permits = Arc::new(Semaphore::new(
        usize::try_from(config.semantic_worker_concurrency).unwrap_or(1),
    ));
    let mut running = tokio::task::JoinSet::new();
    let mut report = PassReport::default();
    for target in targets {
        let Ok(permit) = Arc::clone(&permits).try_acquire_owned() else {
            // No free permit: the target waits for the next pass; its work stays durable.
            refuse(BACKPRESSURE, &target.graph, "concurrency");
            wake.signal();
            continue;
        };
        let state = state.clone();
        let wake = wake.clone();
        running.spawn(async move {
            let outcome = run_engine_stages(&state, &wake, &target).await;
            drop(permit);
            outcome
        });
    }
    let mut handoffs = Vec::new();
    while let Some(joined) = running.join_next().await {
        match joined {
            Ok(outcome) => {
                report.events.extend(outcome.events);
                report.inflight += outcome.inflight;
                handoffs.extend(outcome.handoff);
            }
            Err(error) => {
                tracing::error!(code = STAGE_FAILED, %error, "a semantic worker target panicked");
            }
        }
    }
    // The handoff: the engine's S6 worker activates every generation whose S5 completed.
    if !handoffs.is_empty() {
        let space = bound_space(state).await;
        for service in handoffs {
            let space = space.clone();
            medulla_h_retrieve::semantic_index::run_s6_worker(
                &service,
                &move || space.clone(),
                medulla_kernel::kernel::dispatch_support::authoritative_now_ms(),
            )
            .await;
        }
    }
    report
}

/// The tenant scope the deployment serves, when it names one.
async fn served_tenant_scope(state: &SharedState) -> Option<String> {
    let current = state.read().await;
    let policy = current.context.request_policy().ok()?;
    Some(medulla_server_api::carrier::tenant_scope_of(
        &policy.expected_tenant,
    ))
}

/// The embedding space the bound text embedder pins.
async fn bound_space(
    state: &SharedState,
) -> Option<medulla_index_types::embedding::EmbeddingSpaceRef> {
    let embedder = state.read().await.text_embedder_override.clone();
    medulla_server_ops::api::query_txn::query_support::state_text_encoder_identity(
        embedder.as_ref(),
    )
    .and_then(|identity| {
        medulla_server_ops::api::query_txn::query_support::pin_embedding_space(&identity).ok()
    })
}

/// The bound text embedder: the state's own when its harness injected one, else the process-wide
/// one, else none.
struct StaticEmbedder(&'static dyn medulla_exec::exec::TextEmbedder);

impl medulla_exec::exec::TextEmbedder for StaticEmbedder {
    fn embed(&self, text: &str) -> Result<Vec<f32>, String> {
        self.0.embed(text)
    }
}

async fn bound_embedder(state: &SharedState) -> Option<Arc<dyn medulla_exec::exec::TextEmbedder>> {
    if let Some(bound) = state.read().await.text_embedder_override.clone() {
        return Some(bound.embedder);
    }
    medulla_server_ops::api::query_txn::query_support::uql_text_embedder().map(|embedder| {
        Arc::new(StaticEmbedder(embedder)) as Arc<dyn medulla_exec::exec::TextEmbedder>
    })
}

/// Count a refusal and log it with the subject and no source text.
fn refuse(code: &'static str, subject: &str, reason: &str) {
    medulla_kernel::metrics::process().semantic_worker_refused(code);
    tracing::warn!(code, subject, reason, "semantic stage worker refusal");
}

/// What one target did in one pass.
#[derive(Default)]
struct TargetOutcome {
    events: Vec<WorkerEvent>,
    inflight: u64,
    /// The services whose S5 completed, for the S6 handoff.
    handoff: Vec<Arc<SemanticIndexService>>,
}

/// The stage label of `stage`, when the engine runs it.
fn stage_label(stage: SemanticStage) -> Option<&'static str> {
    match stage {
        SemanticStage::SourceCommit => Some("S1"),
        SemanticStage::GraphProjection => Some("S2"),
        SemanticStage::LexicalIndex => Some("S3"),
        SemanticStage::Vector => Some("S4"),
        SemanticStage::AnnIndex => Some("S5"),
        SemanticStage::ReconcileAndActivate => None,
    }
}

fn now_ms() -> u64 {
    medulla_kernel::kernel::dispatch_support::authoritative_now_ms()
}

/// The authority a binding was admitted under: its tenant, its principal and its effective
/// actor. The source read port fences on exactly these, so the engine reads the source as the
/// actor whose ACL decision the binding embeds, and no other.
fn binding_authority(
    state: &ServerState,
    binding: &SemanticBinding,
) -> Result<CarrierAuthority, String> {
    let (audience, policy_version) = match state.context.request_policy() {
        Ok(policy) => (
            policy.expected_audience.clone(),
            policy.expected_policy_version.clone(),
        ),
        Err(_) => ("medulla".to_string(), "no-auth".to_string()),
    };
    let claims = medulla_identity_core_types::acl::RequestContextClaims {
        principal: binding.actor_scope.clone(),
        tenant: binding.tenant_id.clone(),
        audience,
        agent_id: binding.effective_actor_scope.clone(),
        roles: vec![format!("{SERVICE_ACTOR}-adapter")],
        scopes: [
            "kg:read",
            "kg:write",
            "semantic:source-admit",
            "semantic:stage-claim",
            "semantic:stage-complete",
            "semantic:binding-read",
        ]
        .map(String::from)
        .to_vec(),
        policy_version,
        delegation: Vec::new(),
        node: None,
        priority: None,
        delegation_id: None,
    };
    let context = VerifiedRequestContext::from_verified_claims_with_nonce(
        claims,
        format!("{SERVICE_ACTOR}-session"),
        Some(medulla_types::contract::Nonce::minted()),
    );
    CarrierAuthority::from_verified(&context)
}

/// Everything a lease of one binding needs while it is completed.
struct BindingRun {
    service: Arc<SemanticIndexService>,
    binding: SemanticBinding,
    port: AuthorizedSqlSourceReadPort,
    /// Source entity id to the entity's text at the snapshot the pass read.
    texts: HashMap<String, String>,
    embedder: Option<Arc<dyn medulla_exec::exec::TextEmbedder>>,
}

/// Serve every binding of one graph: admit its wakeups, then claim and complete its stages.
async fn run_engine_stages(
    state: &SharedState,
    wake: &SemanticWake,
    target: &Target,
) -> TargetOutcome {
    let mut outcome = TargetOutcome::default();
    let (persist_dir, persistence) = {
        let current = state.read().await;
        (current.persist_dir.clone(), current.persistence.clone())
    };
    let (Some(persist_dir), Some(persistence)) = (persist_dir, persistence) else {
        refuse(STAGE_FAILED, &target.graph, "no_persistence");
        return outcome;
    };
    let persist_dir = std::path::PathBuf::from(persist_dir);
    let embedder = bound_embedder(state).await;
    let mut runs = Vec::new();
    for entry in &target.bindings {
        match prepare_binding(state, wake, &persist_dir, entry, embedder.clone()).await {
            Ok(Some(run)) => runs.push(run),
            Ok(None) => {}
            Err(reason) => refuse(STAGE_FAILED, &entry.binding_id, &reason),
        }
    }
    if runs.is_empty() {
        return outcome;
    }
    // S1 admission: the wakeups of this graph into every binding built from it.
    if let Err(reason) = admit_wakeups(&persistence, &target.graph, &runs).await {
        refuse(STAGE_FAILED, &target.graph, &reason);
    }
    for run in &runs {
        let mut completed_s5 = false;
        loop {
            let round = serve_round(run, wake, &mut outcome.events).await;
            completed_s5 |= round.completed_s5;
            if round.progressed {
                // A completion published a successor stage (R756.4 event two).
                wake.signal();
            }
            // A round that completed nothing ends the target: refused leases are released and
            // reclaimed by the next wake, never in a tight loop.
            if !round.completed || round.backpressure {
                if round.backpressure {
                    refuse(BACKPRESSURE, &run.binding.binding_id, "batch_cap");
                    wake.signal();
                    tokio::task::yield_now().await;
                }
                break;
            }
        }
        if completed_s5 {
            outcome.handoff.push(Arc::clone(&run.service));
        }
        outcome.inflight += worker_inflight(&run.service);
    }
    outcome
}

/// The binding's owner, its authority, the snapshot of its source and its embedder; `None` when
/// the binding is not ready to be served.
async fn prepare_binding(
    state: &SharedState,
    wake: &SemanticWake,
    persist_dir: &std::path::Path,
    entry: &TargetBinding,
    embedder: Option<Arc<dyn medulla_exec::exec::TextEmbedder>>,
) -> Result<Option<BindingRun>, String> {
    let service = match existing_semantic_service(persist_dir, &entry.tenant, &entry.binding_id) {
        Ok(service) => service,
        Err(error) => return Err(format!("owner_unavailable: {error:?}")),
    };
    let reader = Arc::clone(&service);
    let Some(mut binding) = blocking(move || reader.binding().map_err(|e| e.to_string())).await?
    else {
        return Ok(None);
    };
    // The engine subscribes its consumers before it admits or claims anything, so no stage
    // intent is published to a binding it has not subscribed to.
    {
        let service = Arc::clone(&service);
        blocking(move || {
            service
                .subscribe_stage_consumer(WORKER)
                .and_then(|()| service.subscribe_s6_worker())
                .map_err(|e| e.to_string())
        })
        .await?;
    }
    let snapshot = read_snapshot(state, &entry.selector).await?;
    // A generation is pinned to the source revision observed at S1 admission
    // (MEDULLA-FEDERATED-QUERY-R756.2): a pending head older than the source is replaced by the
    // next generation at the observed revision before anything is admitted.
    if binding.durable_state == SemanticBindingState::Pending && snapshot.nodes.is_empty() {
        // Nothing to index yet: the binding stays pending and keeps its authoring revision, so
        // the first source observed pins the generation (R756.2). A commit signals before its
        // rows are published to the graph, so a wake can find the source still empty; the
        // pass retries a bounded number of times and then waits for the next wake.
        retry_empty_source(wake);
        return Ok(None);
    }
    if binding.durable_state == SemanticBindingState::Pending {
        let owner = Arc::clone(&service);
        let pinned_binding = binding.clone();
        let epoch = snapshot.epoch();
        if let Some(head) = blocking(move || {
            medulla_h_retrieve::semantic_index_runtime::graph_source::pin_pending_graph_binding(
                &owner,
                &pinned_binding,
                epoch,
                now_ms(),
            )
        })
        .await?
        {
            binding = head;
        }
        let owner = Arc::clone(&service);
        let generation = binding.generation;
        let key = format!("engine-semantic-build:{}:{generation}", binding.binding_id);
        blocking(move || {
            owner
                .transition_binding_operation(
                    generation,
                    SemanticBindingState::Building,
                    now_ms(),
                    SERVICE_ACTOR,
                    &key,
                    medulla_types::contract::Nonce::minted(),
                )
                .map(|_| ())
                .map_err(|e| e.to_string())
        })
        .await?;
        let reader = Arc::clone(&service);
        binding = blocking(move || reader.binding().map_err(|e| e.to_string()))
            .await?
            .ok_or_else(|| "binding_vanished".to_string())?;
    }
    let authority = {
        let current = state.read().await;
        binding_authority(&current, &binding)?
    };
    let texts = snapshot
        .nodes
        .iter()
        .map(|(node, text)| {
            (
                graph_source_entity_id(&entry.selector, &binding.tenant_id, node),
                text.clone(),
            )
        })
        .collect();
    let port = AuthorizedSqlSourceReadPort::new(
        persist_dir.to_path_buf(),
        authority,
        semantic_cursor_secret(),
    )
    .with_graph_source(Some(Arc::new(snapshot)));
    Ok(Some(BindingRun {
        service,
        binding,
        port,
        texts,
        embedder,
    }))
}

/// The nodes of the binding's graph text property, read once at one graph version without the
/// reader's row filter: the index covers what the binding was admitted over, and every read of
/// it is filtered to the reader's visible nodes.
async fn read_snapshot(
    state: &SharedState,
    selector: &medulla_index_types::semantic_index::GraphTextPropertyRef,
) -> Result<GraphSourceSnapshot, String> {
    medulla_server_graph::dispatch::shared::ensure_graph_resident(state, &selector.graph_id).await;
    let core = state
        .read()
        .await
        .registry
        .get(&selector.graph_id)
        .map(|entry| entry.core.clone())
        .ok_or_else(|| "graph_not_found".to_string())?;
    medulla_server_router_arms::dispatch::router::graph_source::scan_graph_source(
        &core,
        selector,
        |_, _| true,
    )
}

/// Claim the graph's source-dirty wakeups and admit each into every binding of the graph, a page
/// at a time, then acknowledge it. A failure releases the wakeup and everything after it, so the
/// outbox order the acknowledgements rely on is never skipped.
async fn admit_wakeups(
    persistence: &Arc<dyn medulla_server_api::api::persistence::PersistenceBackend>,
    graph: &str,
    runs: &[BindingRun],
) -> Result<(), String> {
    let fname = medulla_kernel::persist::sanitize(graph);
    persistence
        .subscribe_mutation_outbox(
            &fname,
            ENGINE_SEMANTIC_DIRTY_CONSUMER,
            SEMANTIC_SOURCE_DIRTY_TOPIC,
        )
        .await?;
    let config = knobs();
    let mut budget = OutboxClaimBudget::new(
        u32::try_from(config.semantic_worker_batch_cap).unwrap_or(16),
        config.semantic_worker_lease_ms,
        now_ms(),
    )?;
    let claimed = persistence
        .claim_mutation_outbox(&fname, ENGINE_SEMANTIC_DIRTY_CONSUMER, &mut budget)
        .await?;
    let mut leases = claimed.claims.into_iter();
    while let Some(lease) = leases.next() {
        let admitted = admit_record(&lease, runs).await;
        match admitted {
            Ok(()) => {
                persistence
                    .ack_mutation_outbox(&fname, &lease, now_ms())
                    .await?;
            }
            Err(error) => {
                persistence.release_mutation_outbox(&fname, &lease).await?;
                for rest in leases {
                    persistence.release_mutation_outbox(&fname, &rest).await?;
                }
                return Err(error);
            }
        }
    }
    Ok(())
}

async fn admit_record(lease: &MutationOutboxLease, runs: &[BindingRun]) -> Result<(), String> {
    for run in runs {
        let mut cursor: Option<Vec<u8>> = None;
        loop {
            let service = Arc::clone(&run.service);
            let port = run.port.clone();
            let record = lease.record.clone();
            let page_cursor = cursor.clone();
            let page = blocking(move || {
                service
                    .admit_sql_source_dirty_page(&record, &port, page_cursor.as_deref(), now_ms())
                    .map_err(|e| e.to_string())
            })
            .await?;
            match page.next_cursor {
                Some(next) if !page.complete => cursor = Some(next),
                _ => break,
            }
        }
    }
    Ok(())
}

/// The outcome of one round over the three queue classes.
#[derive(Default)]
struct Round {
    completed: bool,
    completed_s5: bool,
    /// A completion that may have published a successor stage.
    progressed: bool,
    /// A claim returned more than one batch.
    backpressure: bool,
}

/// Claim each queue class once and complete its leases one at a time, in claim order.
async fn serve_round(
    run: &BindingRun,
    wake: &SemanticWake,
    events: &mut Vec<WorkerEvent>,
) -> Round {
    let _ = wake;
    let config = knobs();
    let mut round = Round::default();
    for class in SEMANTIC_STAGE_CLASSES {
        let service = Arc::clone(&run.service);
        let batch = u32::try_from(config.semantic_worker_batch_cap).unwrap_or(16);
        let lease_ms = config.semantic_worker_lease_ms;
        let claimed = blocking(move || {
            let mut budget = OutboxClaimBudget::new(batch, lease_ms, now_ms())?;
            service
                .claim_stage_class(WORKER, class, &mut budget)
                .map_err(|e| e.to_string())
        })
        .await;
        let claimed = match claimed {
            Ok(claimed) => claimed,
            Err(reason) => {
                refuse(STAGE_FAILED, &run.binding.binding_id, &reason);
                continue;
            }
        };
        round.backpressure |= claimed.more_available;
        let mut leases = claimed.claims.into_iter();
        while let Some(lease) = leases.next() {
            add_in_flight(1);
            match complete_lease(run, &lease).await {
                LeaseOutcome::Completed { stage, successor } => {
                    add_in_flight(-1);
                    events.extend([WorkerEvent::Claimed, WorkerEvent::Completed]);
                    round.completed = true;
                    round.progressed |= successor;
                    round.completed_s5 |= stage == Some("S5");
                }
                LeaseOutcome::Skipped => add_in_flight(-1),
                LeaseOutcome::Refused => {
                    add_in_flight(-1);
                    events.extend([WorkerEvent::Claimed, WorkerEvent::Refused]);
                    // A later acknowledgement past a released lease is refused as an outbox gap,
                    // so the rest of the batch is released unworked and the next pass reclaims it.
                    for rest in leases.by_ref() {
                        add_in_flight(1);
                        release(&run.service, &rest).await;
                        add_in_flight(-1);
                    }
                    break;
                }
            }
        }
    }
    round
}

enum LeaseOutcome {
    /// The lease was completed and acknowledged inside the store.
    Completed {
        stage: Option<&'static str>,
        successor: bool,
    },
    /// The lease belongs to a stage the engine does not run itself and was acknowledged.
    Skipped,
    /// The lease was refused, counted and released.
    Refused,
}

async fn release(service: &Arc<SemanticIndexService>, lease: &MutationOutboxLease) {
    let service = Arc::clone(service);
    let lease = lease.clone();
    let _ = blocking(move || {
        service
            .release_stage_lease(&lease)
            .map_err(|e| e.to_string())
    })
    .await;
}

/// Complete one claimed lease under the stage timeout; a refusal releases it.
async fn complete_lease(run: &BindingRun, lease: &MutationOutboxLease) -> LeaseOutcome {
    let config = knobs();
    let reader = Arc::clone(&run.service);
    let owned = lease.clone();
    let validated = blocking(move || {
        reader
            .validate_stage_lease(&owned, &owned.consumer, now_ms())
            .map_err(|e| e.to_string())
    })
    .await;
    let intent = match validated {
        Ok(intent) => intent,
        Err(reason) => {
            refuse(LEASE_LOST, &run.binding.binding_id, &reason);
            release(&run.service, lease).await;
            return LeaseOutcome::Refused;
        }
    };
    let Some(label) = stage_label(intent.stage) else {
        // S6 is the engine S6 worker's; its copy on this consumer is acknowledged and skipped.
        let service = Arc::clone(&run.service);
        let owned = lease.clone();
        let _ = blocking(move || {
            service
                .ack_stage_lease(&owned, now_ms())
                .map_err(|e| e.to_string())
        })
        .await;
        return LeaseOutcome::Skipped;
    };
    medulla_kernel::metrics::process().semantic_worker_claimed(label);
    let work = execute_stage(run, lease, &intent, label);
    let timed = tokio::time::timeout(
        Duration::from_millis(config.semantic_worker_stage_timeout_ms),
        work,
    )
    .await;
    let result = match timed {
        Ok(result) => result,
        Err(_) => Err((STAGE_TIMEOUT, "stage_timeout".to_string())),
    };
    match result {
        Ok(successor) => {
            medulla_kernel::metrics::process().semantic_worker_completed(label);
            // One progress report per lease, so the stall watchdog sees movement.
            medulla_observe::spawn::progress(
                medulla_observe::registry::tasks::ProgressCursor::Opaque(format!(
                    "semantic:{}:{label}:{}",
                    run.binding.binding_id, intent.generation
                )),
                1,
            );
            LeaseOutcome::Completed {
                stage: Some(label),
                successor,
            }
        }
        Err((code, reason)) => {
            refuse(code, &run.binding.binding_id, &reason);
            release(&run.service, lease).await;
            LeaseOutcome::Refused
        }
    }
}

type StageRefusal = (&'static str, String);

fn code_of(detail: &str) -> &'static str {
    if detail.contains("STALE_OUTBOX_LEASE") {
        LEASE_LOST
    } else if detail.contains("SEMANTIC_SOURCE_REVISION_STALE") || detail.contains(SOURCE_STALE) {
        SOURCE_STALE
    } else {
        STAGE_FAILED
    }
}

fn failure(error: impl std::fmt::Display) -> StageRefusal {
    let detail = error.to_string();
    (code_of(&detail), detail)
}

/// Run the stage of `intent` for the lease; `Ok(true)` when the completion may have published a
/// successor stage.
async fn execute_stage(
    run: &BindingRun,
    lease: &MutationOutboxLease,
    intent: &SemanticStageIntent,
    label: &'static str,
) -> Result<bool, StageRefusal> {
    if intent.stage == SemanticStage::SourceCommit {
        return complete_source_stage(run, lease, intent).await;
    }
    let entity = intent
        .scope
        .source_entity_id()
        .ok_or((STAGE_FAILED, "stage_not_entity_scoped".to_string()))?
        .to_string();
    let text = run
        .texts
        .get(&entity)
        .ok_or((SOURCE_STALE, "entity_absent".to_string()))?;
    let content = SemanticDigest::from_bytes(Sha256::digest(text.as_bytes()).into());
    if matches!(
        intent.stage,
        SemanticStage::GraphProjection | SemanticStage::Vector
    ) {
        // The text the stage embeds is the text S1 committed.
        let service = Arc::clone(&run.service);
        let (generation, entity_id) = (intent.generation, entity.clone());
        let manifest = blocking(move || {
            service
                .sql_source_manifest(generation, &entity_id)
                .map_err(|e| e.to_string())
        })
        .await
        .map_err(failure)?;
        if manifest.is_none_or(|manifest| manifest.source_content_digest != content) {
            return Err((SOURCE_STALE, "source_changed".to_string()));
        }
    }
    let input = match intent.stage {
        SemanticStage::GraphProjection => EngineStageInput::Projection {
            source_text_digest: content,
        },
        SemanticStage::LexicalIndex => EngineStageInput::Lexical,
        SemanticStage::Vector => {
            let embedder = run
                .embedder
                .clone()
                .ok_or((NO_EMBEDDER, "no_embedder".to_string()))?;
            let text = text.clone();
            let values = blocking(move || embedder.embed(&text))
                .await
                .map_err(failure)?;
            EngineStageInput::Vector { values }
        }
        SemanticStage::AnnIndex => EngineStageInput::Ann,
        _ => return Err((STAGE_FAILED, format!("no_builder_for_{label}"))),
    };
    let service = Arc::clone(&run.service);
    let (built_from, lease) = (intent.clone(), lease.clone());
    blocking(move || {
        let now = now_ms();
        let built = service
            .build_engine_stage(&built_from, input, now)
            .map_err(|e| e.to_string())?;
        let successor = built.successor.is_some();
        match built.artifact {
            EngineStageArtifact::Stage(artifact) => service
                .complete_stage(
                    &lease,
                    &built.transition,
                    &artifact,
                    built.successor.as_ref(),
                    now,
                )
                .map_err(|e| e.to_string())?,
            EngineStageArtifact::Generation(artifact) => service
                .complete_generation_stage(
                    &lease,
                    &built.transition,
                    &artifact,
                    built.successor.as_ref(),
                    now,
                )
                .map_err(|e| e.to_string())?,
        };
        // Whatever stage this was, its completion may have made the next one claimable.
        let _ = successor;
        Ok(true)
    })
    .await
    .map_err(failure)
}

/// S1: the source row is re-read by the server and the completion goes through the same adapter
/// an external worker reaches; the worker never supplies the source.
async fn complete_source_stage(
    run: &BindingRun,
    lease: &MutationOutboxLease,
    intent: &SemanticStageIntent,
) -> Result<bool, StageRefusal> {
    let entity = intent
        .scope
        .source_entity_id()
        .ok_or((STAGE_FAILED, "stage_not_entity_scoped".to_string()))?
        .to_string();
    let binding = run.binding.clone();
    let port = run.port.clone();
    let located = {
        let (port, binding, entity) = (port.clone(), binding.clone(), entity.clone());
        blocking(move || {
            port.graph_page_cursor_of(&binding, &entity)
                .map_err(|e| format!("{e:?}"))
        })
        .await
        .map_err(failure)?
    };
    let Some(page_cursor) = located else {
        return Err((SOURCE_STALE, "entity_absent".to_string()));
    };
    let adapter = SemanticIndexServerAdapter::new(Arc::clone(&run.service));
    let claim = adapter
        .claim_sql_source(
            0,
            port.clone(),
            binding.clone(),
            intent.clone(),
            page_cursor,
        )
        .await
        .map_err(|_| (SOURCE_STALE, "source_revision_moved".to_string()))?;
    let lease_ms = knobs().semantic_worker_lease_ms;
    let transition = SemanticStageTransition {
        intent: intent.clone(),
        receipt: SemanticStageReceipt {
            intent_digest: intent.intent_digest,
            output_digest: intent.input_digest,
            cursor: "cursor:engine:s1".to_string(),
            // The completion is stamped at the latest instant its lease allows, so it is never
            // earlier than the decision it completes.
            completed_at: format!("unix-ms:{}", claim.decision_at_ms.saturating_add(lease_ms)),
            outcome: SemanticStageOutcome::Completed,
        },
        generation_checkpoint: None,
    };
    adapter
        .complete_sql_source_stage_as(
            0,
            WORKER,
            port,
            binding,
            SqlSourceStageCompletion {
                lease: lease.clone(),
                transition,
                claim,
                successor: None,
            },
            now_ms(),
        )
        .await
        .map(|_| true)
        .map_err(|response| {
            failure(format!(
                "{} {}",
                response.error.unwrap_or_default(),
                response.error_detail.unwrap_or_default()
            ))
        })
}

/// The leases the worker's own consumers still hold on `service`.
fn worker_inflight(service: &SemanticIndexService) -> u64 {
    let now = now_ms();
    match service.worker_stage_status(WORKER, now) {
        Ok(statuses) => {
            let lag = statuses
                .iter()
                .map(|status| status.oldest_pending_age_ms)
                .max()
                .unwrap_or(0);
            medulla_kernel::metrics::process().set_semantic_worker_lag_ms(lag);
            statuses
                .iter()
                .map(|status| u64::from(status.inflight))
                .sum()
        }
        Err(_) => 0,
    }
}

/// Run one synchronous owner operation off the async worker.
async fn blocking<T, F>(work: F) -> Result<T, String>
where
    T: Send + 'static,
    F: FnOnce() -> Result<T, String> + Send + 'static,
{
    match tokio::task::spawn_blocking(work).await {
        Ok(result) => result,
        Err(_) => Err("blocking task could not be scheduled".to_string()),
    }
}

/// The retries a wake that found an empty source may schedule: five in one second.
fn retry_empty_source(wake: &SemanticWake) {
    use medulla_kernel::lock_recovery::LockRecovery;
    use std::sync::Mutex;
    use std::time::Instant;
    static WINDOW: Mutex<Option<(Instant, u32)>> = Mutex::new(None);
    let allowed = {
        // The window is a self-correcting rate limiter -- it expires within one
        // second -- so a poisoned hold is recovered AND reported.
        let mut window = WINDOW.lock_recovering("semantic stage worker retry window");
        let now = Instant::now();
        match window.as_mut() {
            Some((since, used)) if now.duration_since(*since) < Duration::from_secs(1) => {
                *used += 1;
                *used <= 5
            }
            _ => {
                *window = Some((now, 1));
                true
            }
        }
    };
    if allowed {
        let wake = wake.clone();
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(100)).await;
            wake.signal();
        });
    }
}
