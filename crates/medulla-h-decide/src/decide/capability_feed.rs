//! The capability index feed (MEDULLA-DECISION-ENGINE-R172.7.2, R172.12.3).
//!
//! Two durable Agent Library outbox consumers keep the resident capability
//! index current without a rebuild:
//!
//! * the component consumer reads `medulla.agent-component.revision.v1`: a
//!   published tool or skill is upserted, a retired or withdrawn component is
//!   tombstoned;
//! * the surface consumer reads `medulla.connector-pack.surface.v1`, which an
//!   applied pack projection leaves in its own commit: the member's declared
//!   `appliesTo` / `executes` classes and its pack origin are upserted onto the
//!   record.
//!
//! Records are embedded by the configured embedder under the ACTIVE embedding
//! generation of the commons graph (DECISIONS DE-R172.7.2): the record carries
//! that generation's digest as its embedding version and its dimension, so the
//! R172.6 pin refuses a mixed space. With no generation declared, or an
//! embedder that fails, the feed refuses `EMBEDDING_UNAVAILABLE`, leaves the
//! lease unresolved (the kernel redelivers it) and indexes nothing -- never a
//! zero vector. A record whose text did not change keeps its old vector until
//! it is republished. The feed runs beside `connector_pack_projection::spawn`
//! and reads the same outbox the projection worker does; there is no
//! client-side feed and no client-side index.

use std::collections::BTreeSet;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use medulla_agent_types::agent_component::{
    AgentComponentEntry, AgentComponentKind, AgentComponentMutationKind,
};
use medulla_agent_types::agent_library::AgentLibraryLifecycle;
use medulla_catalog_types::connector_pack::{
    PackSurfaceEvent, PackSurfaceFacts, CONNECTOR_PACK_SURFACE_TOPIC,
};
use medulla_decision_memory::memory::capability_index::{CapabilityIndex, IndexRefusal};
use medulla_decision_statistical_types::decision::DecisionPolicy;
use medulla_mutation_types::mutation_scope::MutationOutboxLease;
use medulla_persistence_records::agent_component::events::{Applied, EventFault};
use medulla_persistence_records::agent_component::AGENT_COMPONENT_OUTBOX_TOPIC;
use medulla_persistence_records::agent_library::AgentLibraryStore;
use medulla_transaction::OutboxWrite;
use medulla_transaction::{OutboxClaimBudget, OutboxRejectReason};
use medulla_types_contract::contract::{OpaqueId, TenantId};
use tokio::sync::RwLock;
use {
    medulla_decision_policy_types::decision::capability_designation::CapabilityRecord,
    medulla_decision_policy_types::decision::capability_designation::DesignationKnobs,
    medulla_decision_policy_types::decision::capability_designation::EntityKind,
    medulla_decision_policy_types::decision::capability_designation::PackOrigin,
};

use medulla_h_decide_base::decide::stat_designation::shared_capability_index;
use medulla_h_decide_runlog_policy_activation::decide::stat_generation_cycle::ConfiguredEmbedder;
use medulla_h_decide_runlog_policy_activation::decide::stat_generation_cycle::Reembedder;

/// The component consumer's durable name on every tenant's outbox.
pub const COMPONENT_CONSUMER: &str = "capability-feed-component-v1";
/// The surface consumer's durable name on every tenant's outbox.
pub const SURFACE_CONSUMER: &str = "capability-feed-surface-v1";
/// The graph whose active embedding generation embeds the feed's records.
const COMMONS_GRAPH: &str = "__commons__";
/// The label a failed blocking store task names.
const BLOCKING_TASK: &str = "capability feed";

/// Start the singleton feed worker.
pub fn spawn(state: Arc<RwLock<medulla_server_api::state::ServerState>>) {
    medulla_observe::lifecycle::spawn_until_stopped(run(state));
}

async fn run(state: Arc<RwLock<medulla_server_api::state::ServerState>>) {
    let knobs = DesignationKnobs::from_policy(&DecisionPolicy::engine_default());
    let idle = Duration::from_millis(knobs.feed_idle_ms);
    let embedder: Arc<dyn Reembedder> = Arc::new(ConfiguredEmbedder(
        medulla_server_ops::api::ingest::embedder::EmbedderConfig::from_env(),
    ));
    let subscribed = AtomicBool::new(false);
    loop {
        let tenant = match deployment_tenant(&state).await {
            Ok(tenant) => tenant,
            Err(error) => {
                tracing::warn!(code = "CAPABILITY_FEED_SWEEP_FAILED", %error, "capability feed has no tenant");
                tokio::time::sleep(idle).await;
                continue;
            }
        };
        match sweep(&state, &tenant, &embedder, &subscribed).await {
            Ok(true) => {}
            Ok(false) => tokio::time::sleep(idle).await,
            Err(error) => {
                tracing::warn!(code = "CAPABILITY_FEED_SWEEP_FAILED", %error, "capability feed sweep failed");
                tokio::time::sleep(idle).await;
            }
        }
    }
}

async fn deployment_tenant(
    state: &Arc<RwLock<medulla_server_api::state::ServerState>>,
) -> Result<String, String> {
    let (anonymous, server) = {
        let state = state.read().await;
        (state.local_anonymous, state.context.clone())
    };
    if anonymous {
        Ok(
            medulla_server_api_knob_config::authority_context::VerifiedRequestContext::anonymous_local(None)
                .tenant()
                .to_string(),
        )
    } else {
        Ok(server.request_policy()?.expected_tenant.clone())
    }
}

/// The version and dimension of the commons graph's active embedding
/// generation (the one resolution of [`super::stat_generation_space`]), or
/// the typed refusal when none is declared.
async fn active_generation(
    state: &Arc<RwLock<medulla_server_api::state::ServerState>>,
    store: &Arc<AgentLibraryStore>,
    tenant: &str,
) -> Result<(String, u16), String> {
    let unavailable = |why: &str| {
        format!(
            "EMBEDDING_UNAVAILABLE: the capability feed has no active embedding generation: {why}"
        )
    };
    let scope = medulla_types::tenant_identity::tenant_scope_of(tenant);
    let space =
        medulla_h_decide_runlog_policy_activation::decide::stat_generation_space::active_space(
            state,
            store,
            &scope,
            COMMONS_GRAPH,
        )
        .await
        .map_err(|error| unavailable(&error))?
        .ok_or_else(|| unavailable("the commons generation declares no embedding space"))?;
    let dim = u16::try_from(space.dimensions)
        .map_err(|_| unavailable("the declared dimension does not fit a record"))?;
    Ok((space.space_digest, dim))
}

/// One sweep over both streams of `tenant`. Returns whether it did any work,
/// so an idle worker backs off.
pub async fn sweep(
    state: &Arc<RwLock<medulla_server_api::state::ServerState>>,
    tenant: &str,
    embedder: &Arc<dyn Reembedder>,
    subscribed: &AtomicBool,
) -> Result<bool, String> {
    let store = medulla_persistence_records::agent_library::shared_agent_library(state).await?;
    if !subscribed.load(Ordering::Acquire) {
        for (consumer, topic) in [
            (COMPONENT_CONSUMER, AGENT_COMPONENT_OUTBOX_TOPIC),
            (SURFACE_CONSUMER, CONNECTOR_PACK_SURFACE_TOPIC),
        ] {
            let (store, tenant) = (Arc::clone(&store), tenant.to_string());
            medulla_server_api::api::dispatch_support::blocking_task(BLOCKING_TASK, move || {
                store.outbox_subscribe(&tenant, consumer, topic)
            })
            .await?;
        }
    }
    let index = shared_capability_index(&*state.read().await);
    let knobs = DesignationKnobs::from_policy(&DecisionPolicy::engine_default());
    let mut progressed = false;
    // Read the generation BEFORE claiming. Without one no row can be applied,
    // and a claimed row that defers keeps its lease for `feed_lease_ms`: every
    // later row of its stream then fails to acknowledge (the order gap), so the
    // whole stream would stall a full lease behind rows that were never
    // applicable. Unclaimed rows wait and flow the moment a generation exists.
    let generation = match active_generation(state, &store, tenant).await {
        Ok(generation) => generation,
        Err(error) => {
            tracing::debug!(%error, "capability feed waits for an active embedding generation");
            return Ok(false);
        }
    };
    // A generation that activated since the shard was pinned: rebuild the shard in the active
    // space before any row is claimed, so no row defers on the old pin.
    // A re-seat that cannot run (an embedder that fails, a library that cannot be read) never
    // stops the feed: the rows wait exactly as they did before, and the next sweep tries again.
    match reseat(state, &store, tenant, embedder, &generation).await {
        Ok(reseated) => progressed |= reseated,
        Err(error) => {
            tracing::warn!(code = "CAPABILITY_FEED_RESEAT_DEFERRED", %error, "capability index re-seat deferred");
        }
    }
    if !subscribed.load(Ordering::Acquire) {
        // Once per process, before the streams resume: the subscription is
        // idempotent, so a load that fails runs again on the next sweep.
        hydrate(state, &store, tenant, embedder, &generation).await?;
        subscribed.store(true, Ordering::Release);
    }
    let generation: Result<(String, u16), String> = Ok(generation);
    for consumer in [COMPONENT_CONSUMER, SURFACE_CONSUMER] {
        let claims = claim(&store, tenant, consumer, &knobs).await?;
        progressed |= !claims.is_empty();
        if claims.is_empty() {
            continue;
        }
        for lease in claims {
            let outcome = match &generation {
                Err(error) => Err(Settle::Retry(error.clone())),
                Ok(generation) => {
                    // Embedding is a blocking call: run the row off the reactor.
                    let work = (
                        Arc::clone(&index),
                        Arc::clone(&store),
                        tenant.to_string(),
                        lease.record.intent.payload.clone(),
                        generation.clone(),
                        Arc::clone(embedder),
                    );
                    medulla_kernel::kernel::dispatch_support::spawn_blocking(move || {
                        let (index, store, tenant, payload, generation, embedder) = work;
                        if consumer == COMPONENT_CONSUMER {
                            component_rows(
                                &index,
                                &store,
                                &tenant,
                                &payload,
                                &generation,
                                embedder.as_ref(),
                            )
                        } else {
                            surface_row(
                                &index,
                                &store,
                                &tenant,
                                &payload,
                                &generation,
                                embedder.as_ref(),
                            )
                        }
                    })
                    .await
                    .map_err(|error| format!("capability feed row task failed: {error}"))?
                }
            };
            let deferred = matches!(outcome, Err(Settle::Retry(_)));
            settle(
                &store,
                tenant,
                consumer,
                (lease, knobs.feed_lease_ms),
                outcome,
            )
            .await?;
            if deferred {
                // The rows after a deferred one cannot be acknowledged before
                // it resolves; they are redelivered with it.
                break;
            }
        }
    }
    Ok(progressed)
}

/// Every published tool and skill of `tenant`, with the entity kind the index files it under.
async fn published_components(
    store: &Arc<AgentLibraryStore>,
    tenant: &str,
) -> Result<Vec<(AgentComponentEntry, EntityKind)>, String> {
    let knobs = DesignationKnobs::from_policy(&DecisionPolicy::engine_default());
    let max_rows = knobs.max_records_per_shard;
    let (blocking_store, owned_tenant) = (Arc::clone(store), tenant.to_string());
    let components =
        medulla_server_api::api::dispatch_support::blocking_task(BLOCKING_TASK, move || {
            blocking_store.component_heads_with_prefix(&owned_tenant, "", max_rows)
        })
        .await?;
    Ok(components
        .into_iter()
        .filter(|component| component.lifecycle == AgentLibraryLifecycle::Published)
        .filter_map(|component| entity_kind(component.kind).map(|kind| (component, kind)))
        .collect())
}

/// Re-seat the tenant's shard on the active generation.
///
/// A shard is pinned to the embedding space of its first record. When a new commons generation
/// activates, every record the shard holds is in the previous space, so a row embedded in the
/// new one would be refused `DESIGNATION_EMBEDDING_VERSION_MISMATCH` and deferred for ever.
/// The feed therefore rebuilds the shard in the active space before it claims any row: each
/// published component is re-embedded, and what the surface rows added to its record (applied
/// classes, executed classes, pack origin) carries over. Returns whether a re-seat ran.
async fn reseat(
    state: &Arc<RwLock<medulla_server_api::state::ServerState>>,
    store: &Arc<AgentLibraryStore>,
    tenant: &str,
    embedder: &Arc<dyn Reembedder>,
    generation: &(String, u16),
) -> Result<bool, String> {
    let index = shared_capability_index(&*state.read().await);
    let Ok(tenant_id) = TenantId::new(tenant) else {
        return Ok(false);
    };
    let Some(shard) = index.shard(Some(&tenant_id)) else {
        return Ok(false);
    };
    let held = shard.snapshot();
    let stale = held
        .pin()
        .is_some_and(|pin| pin.embedding_version != generation.0 || pin.dim != generation.1);
    if !stale {
        return Ok(false);
    }
    let published = published_components(store, tenant).await?;
    // Nothing to re-embed: the shard keeps what it holds rather than being emptied.
    if published.is_empty() {
        return Ok(false);
    }
    let generation = generation.clone();
    let reseated_from = held.pin().map(|pin| pin.embedding_version.clone());
    let embedder = Arc::clone(embedder);
    medulla_kernel::kernel::dispatch_support::spawn_blocking(move || {
        let texts: Vec<String> = published
            .iter()
            .map(|(component, _)| embedding_text(component))
            .collect();
        let vectors = if texts.is_empty() {
            Vec::new()
        } else {
            embedder.embed(&texts)?
        };
        if vectors.len() != published.len() {
            return Err("EMBEDDING_UNAVAILABLE: the embedder returned another number of vectors".to_string());
        }
        let mut records = Vec::with_capacity(published.len());
        for ((component, kind), vector) in published.iter().zip(vectors) {
            if vector.len() != usize::from(generation.1) {
                return Err(format!(
                    "EMBEDDING_UNAVAILABLE: the embedder returned {} dimensions; the active generation has {}",
                    vector.len(),
                    generation.1
                ));
            }
            let Ok(mut record) = record_of(component, *kind, &generation) else {
                continue;
            };
            if let Some(old) = held.record(&record.entity_id) {
                record.ontology_type = old.ontology_type.clone();
                record.swappable_with = old.swappable_with.clone();
                record.applies_to = old.applies_to.clone();
                record.executes = old.executes.clone();
                record.pack = old.pack.clone();
            }
            records.push((record, vector));
        }
        let count = records.len();
        shard
            .reindex(records)
            .map_err(|refusal| format!("{}: {refusal:?}", refusal.code()))?;
        tracing::debug!(
            target: "medulla::designation",
            from = ?reseated_from,
            to = %generation.0,
            records = count,
            "capability index re-seated on the active embedding generation"
        );
        Ok(true)
    })
    .await
    .map_err(|error| format!("capability feed re-seat task failed: {error}"))?
}

/// Load every published tool and skill of `tenant` into the resident index
/// once per process, before the feed resumes its streams.
///
/// The index lives in memory, while the consumer cursors are durable: after a
/// restart the cursors are past every row already applied, so without this the
/// index would stay empty until each component is republished. A record a
/// later row carries at an older revision is never replaced (see [`upsert`]).
/// The feed runs it only once a generation is active, and a load that fails
/// runs again on the next sweep.
async fn hydrate(
    state: &Arc<RwLock<medulla_server_api::state::ServerState>>,
    store: &Arc<AgentLibraryStore>,
    tenant: &str,
    embedder: &Arc<dyn Reembedder>,
    generation: &(String, u16),
) -> Result<(), String> {
    let published = match published_components(store, tenant).await {
        Ok(published) => published,
        Err(error) => {
            // More components than one shard holds: the index could not
            // hold them either; the streams still keep it current.
            tracing::warn!(code = "CAPABILITY_FEED_HYDRATE_SKIPPED", %error, "capability feed did not load the published components");
            return Ok(());
        }
    };
    if published.is_empty() {
        return Ok(());
    }
    let generation = generation.clone();
    let index = shared_capability_index(&*state.read().await);
    let embedder = Arc::clone(embedder);
    medulla_kernel::kernel::dispatch_support::spawn_blocking(move || {
        let texts: Vec<String> = published
            .iter()
            .map(|(component, _)| embedding_text(component))
            .collect();
        let vectors = embedder.embed(&texts)?;
        if vectors.len() != published.len() {
            return Err("EMBEDDING_UNAVAILABLE: the embedder returned another number of vectors".to_string());
        }
        for ((component, kind), vector) in published.iter().zip(vectors) {
            if vector.len() != usize::from(generation.1) {
                return Err(format!(
                    "EMBEDDING_UNAVAILABLE: the embedder returned {} dimensions; the active generation has {}",
                    vector.len(),
                    generation.1
                ));
            }
            let record = match record_of(component, *kind, &generation) {
                Ok(record) => record,
                Err(Settle::Retry(error) | Settle::Reject(_, error)) => {
                    tracing::warn!(code = "CAPABILITY_FEED_HYDRATE_SKIPPED", component = component.component_id.as_str(), %error, "capability feed skipped a component it cannot index");
                    continue;
                }
            };
            match upsert(&index, record, vector) {
                Ok(()) => {}
                Err(Settle::Retry(error)) => return Err(error),
                Err(Settle::Reject(_, error)) => {
                    tracing::warn!(code = "CAPABILITY_FEED_HYDRATE_SKIPPED", component = component.component_id.as_str(), %error, "capability feed skipped a component it cannot index");
                }
            }
        }
        Ok(())
    })
    .await
    .map_err(|error| format!("capability feed hydrate task failed: {error}"))?
}

/// How one leased row ends.
enum Settle {
    /// Leave the lease unresolved: the kernel redelivers it after the lease.
    Retry(String),
    /// The row can never be applied.
    Reject(OutboxRejectReason, String),
}

impl Settle {
    /// Whether the fault may be gone at the next delivery.
    fn passes(&self) -> bool {
        matches!(self, Self::Retry(_))
    }
}

async fn claim(
    store: &Arc<AgentLibraryStore>,
    tenant: &str,
    consumer: &'static str,
    knobs: &DesignationKnobs,
) -> Result<Vec<MutationOutboxLease>, String> {
    let now_ms = medulla_kernel::kernel::dispatch_support::authoritative_now_ms();
    let mut budget =
        OutboxClaimBudget::new(knobs.feed_claim_limit as u32, knobs.feed_lease_ms, now_ms)?;
    let (store, tenant) = (Arc::clone(store), tenant.to_string());
    medulla_server_api::api::dispatch_support::blocking_task(BLOCKING_TASK, move || {
        store.outbox_claim(&tenant, consumer, &mut budget)
    })
    .await
    .map(|outcome| outcome.claims)
}

async fn settle(
    store: &Arc<AgentLibraryStore>,
    tenant: &str,
    consumer: &'static str,
    (lease, lease_ms): (MutationOutboxLease, u64),
    outcome: Result<(), Settle>,
) -> Result<(), String> {
    // The row settles at the instant its lease was granted: the lease is fenced by its epoch, so
    // a row that took longer than one lease still resolves when nobody claimed it again.
    let now_ms = lease.lease_until_ms.saturating_sub(lease_ms);
    let (store, tenant) = (Arc::clone(store), tenant.to_string());
    match outcome {
        Ok(()) => {
            medulla_server_api::api::dispatch_support::blocking_task(BLOCKING_TASK, move || {
                store.outbox_ack(&tenant, &lease, now_ms)
            })
            .await
        }
        Err(Settle::Retry(error)) => {
            tracing::warn!(code = "CAPABILITY_FEED_ROW_DEFERRED", consumer, %error, "capability feed row stays leased and is redelivered");
            Ok(())
        }
        Err(Settle::Reject(reason, error)) => {
            tracing::warn!(code = "CAPABILITY_FEED_ROW_REJECTED", consumer, %error, "capability feed row rejected");
            let write = OutboxWrite::Reject {
                lease: Box::new(lease),
                reason,
                now_ms,
            };
            medulla_server_api::api::dispatch_support::blocking_task(BLOCKING_TASK, move || {
                store.outbox_write(&tenant, write).map(drop)
            })
            .await
        }
    }
}

/// What a component kind designates as, or `None` when it is not designatable.
fn entity_kind(kind: AgentComponentKind) -> Option<EntityKind> {
    match kind {
        AgentComponentKind::Tool => Some(EntityKind::Tool),
        AgentComponentKind::Skill => Some(EntityKind::Skill),
        _ => None,
    }
}

/// The text a record is embedded from.
fn embedding_text(component: &AgentComponentEntry) -> String {
    format!(
        "{}\n{}\n{}",
        component.component_id,
        component.summary,
        component.declared_capabilities.join(" ")
    )
}

/// The record of a published component, before its embedding is attached.
fn record_of(
    component: &AgentComponentEntry,
    kind: EntityKind,
    generation: &(String, u16),
) -> Result<CapabilityRecord, Settle> {
    let invalid = |error: String| Settle::Reject(OutboxRejectReason::InvalidEvent, error);
    Ok(CapabilityRecord {
        tenant_id: Some(TenantId::new(component.tenant_id.as_str()).map_err(invalid)?),
        entity_id: OpaqueId::new(component.component_id.as_str())
            .map_err(|error| Settle::Reject(OutboxRejectReason::InvalidEvent, error))?,
        entity_kind: kind,
        capabilities: component.declared_capabilities.iter().cloned().collect(),
        ontology_type: None,
        policy_tags: component.classification.iter().cloned().collect(),
        swappable_with: BTreeSet::new(),
        embedding_version: generation.0.clone(),
        dim: generation.1,
        record_revision: component.entry_revision,
        applies_to: BTreeSet::new(),
        executes: BTreeSet::new(),
        pack: None,
    })
}

/// Embed one text under the generation's dimension.
fn embed_one(
    embedder: &dyn Reembedder,
    text: String,
    generation: &(String, u16),
) -> Result<Vec<f32>, Settle> {
    let vectors = embed_all(embedder, vec![text], generation)?;
    Ok(vectors.into_iter().flatten().collect())
}

/// Embed `texts` in one call under the generation's dimension, one vector for each.
fn embed_all(
    embedder: &dyn Reembedder,
    texts: Vec<String>,
    generation: &(String, u16),
) -> Result<Vec<Vec<f32>>, Settle> {
    if texts.is_empty() {
        return Ok(Vec::new());
    }
    let vectors = embedder.embed(&texts).map_err(Settle::Retry)?;
    if vectors.len() != texts.len() {
        return Err(Settle::Retry(format!(
            "EMBEDDING_UNAVAILABLE: {} vectors returned for {} texts",
            vectors.len(),
            texts.len()
        )));
    }
    let wrong = |vector: &&Vec<f32>| vector.len() != usize::from(generation.1);
    if let Some(vector) = vectors.iter().find(wrong) {
        return Err(Settle::Retry(format!(
            "EMBEDDING_UNAVAILABLE: the embedder returned {} dimensions; the active generation has {}",
            vector.len(),
            generation.1
        )));
    }
    Ok(vectors)
}

/// Apply one upsert, mapping an index refusal to how the row ends.
fn upsert(
    index: &CapabilityIndex,
    record: CapabilityRecord,
    vector: Vec<f32>,
) -> Result<(), Settle> {
    let existing_revision = index.shard(record.tenant_id.as_ref()).and_then(|shard| {
        shard
            .snapshot()
            .record(&record.entity_id)
            .map(|held| held.record_revision)
    });
    // A redelivered older revision never replaces a newer record.
    if existing_revision.is_some_and(|held| held > record.record_revision) {
        return Ok(());
    }
    index
        .upsert(record, vector)
        .map(drop)
        .map_err(|refusal| match refusal {
            IndexRefusal::MalformedVector { .. } | IndexRefusal::InvalidRecord { .. } => {
                Settle::Reject(
                    OutboxRejectReason::DomainRefused,
                    refusal.code().to_string(),
                )
            }
            other => Settle::Retry(format!("{}: {other:?}", other.code())),
        })
}

/// Apply the revisions one event names. Each is tried: one that fails holds none of the others
/// back, and an event delivered again leaves what is in the index as it is.
fn component_rows(
    index: &CapabilityIndex,
    store: &AgentLibraryStore,
    tenant: &str,
    payload: &[u8],
    generation: &(String, u16),
    embedder: &dyn Reembedder,
) -> Result<(), Settle> {
    let invalid = |error: String| Settle::Reject(OutboxRejectReason::InvalidEvent, error);
    let (_, components) = store
        .components_of_event(tenant, payload, |kind| entity_kind(kind).is_some())
        .map_err(|fault| match fault {
            EventFault::Invalid(error) => invalid(error),
            EventFault::Unreadable(error) => Settle::Retry(error),
        })?;
    let tenant_id = TenantId::new(tenant).map_err(invalid)?;
    let mut applied = Applied::default();
    let mut live = Vec::new();
    for (change, component) in components {
        let named = component.map_err(invalid).and_then(|component| {
            let entity_id = OpaqueId::new(component.component_id.as_str()).map_err(invalid)?;
            Ok((entity_id, component))
        });
        let (entity_id, component) = match named {
            Ok(named) => named,
            Err(fault) => {
                applied.note(Err(fault), Settle::passes);
                continue;
            }
        };
        let gone = matches!(
            change,
            AgentComponentMutationKind::Retire | AgentComponentMutationKind::Withdraw
        ) || component.lifecycle != AgentLibraryLifecycle::Published;
        if !gone {
            live.push((entity_id, component));
            continue;
        }
        let removed = match index.tombstone(Some(&tenant_id), &entity_id) {
            Ok(_) | Err(IndexRefusal::UnknownEntity { .. }) => Ok(()),
            Err(other) => Err(Settle::Retry(format!("{}: {other:?}", other.code()))),
        };
        applied.note(removed, Settle::passes);
    }
    let texts = live.iter().map(|(_, one)| embedding_text(one)).collect();
    let vectors = embed_all(embedder, texts, generation)?;
    for ((entity_id, component), vector) in live.iter().zip(vectors) {
        let Some(kind) = entity_kind(component.kind) else {
            continue;
        };
        let indexed = record_of(component, kind, generation).and_then(|mut record| {
            // Pack facts arrive on the surface stream; a republish keeps them.
            if let Some(held) = index
                .shard(Some(&tenant_id))
                .and_then(|shard| shard.snapshot().record(entity_id).cloned())
            {
                record.applies_to = held.applies_to;
                record.executes = held.executes;
                record.pack = held.pack;
            }
            upsert(index, record, vector)
        });
        applied.note(indexed, Settle::passes);
    }
    applied.end()
}

fn surface_row(
    index: &CapabilityIndex,
    store: &Arc<AgentLibraryStore>,
    tenant: &str,
    payload: &[u8],
    generation: &(String, u16),
    embedder: &dyn Reembedder,
) -> Result<(), Settle> {
    let event: PackSurfaceEvent = medulla_storage_recovery::codec::decode_ledger_record(payload)
        .map_err(|error| Settle::Reject(OutboxRejectReason::InvalidEvent, error.to_string()))?;
    if event.tenant_id != tenant {
        return Err(Settle::Reject(
            OutboxRejectReason::InvalidEvent,
            "the surface event names another tenant than its outbox".to_string(),
        ));
    }
    for facts in &event.members {
        surface_member(index, store, tenant, &event, facts, generation, embedder)?;
    }
    Ok(())
}

fn surface_member(
    index: &CapabilityIndex,
    store: &Arc<AgentLibraryStore>,
    tenant: &str,
    event: &PackSurfaceEvent,
    facts: &PackSurfaceFacts,
    generation: &(String, u16),
    embedder: &dyn Reembedder,
) -> Result<(), Settle> {
    let component = store
        .current_component(tenant, &facts.component_id)
        .map_err(Settle::Retry)?;
    let Some(component) = component else {
        return Ok(());
    };
    let Some(kind) = entity_kind(component.kind) else {
        return Ok(());
    };
    // Only a published component designates; the component stream tombstones
    // the rest.
    if component.lifecycle != AgentLibraryLifecycle::Published {
        return Ok(());
    }
    let mut record = record_of(&component, kind, generation)?;
    record.applies_to = facts.applies_to.clone();
    record.executes = facts.executes.clone();
    record.pack = Some(PackOrigin {
        connector: event.connector.clone(),
        binding_revision: event.binding_revision,
        pack_digest: event.pack_digest.clone(),
        entry_digest: component.content_digest.clone(),
    });
    let vector = embed_one(embedder, embedding_text(&component), generation)?;
    upsert(index, record, vector)
}
