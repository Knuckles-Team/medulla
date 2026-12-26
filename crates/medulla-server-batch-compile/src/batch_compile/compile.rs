//! Canonical MutationBatch construction from validated methods.

use std::collections::BTreeMap;
use std::sync::Arc;

use sha2::{Digest, Sha256};

use medulla_graph_core::graph::GraphCore;
use medulla_mutation_types::mutation_scope::DurabilityDomain;
use medulla_mutation_types::mutation_scope::MutationOutboxIntent;
use medulla_mutation_types::mutation_scope::MutationScopeIdentity;
use medulla_mutation_types::mutation_scope::MutationSurface;
use medulla_mutation_types::mutation_scope::MUTATION_BATCH_VERSION;
use medulla_protocol_types::mutation_batch::MutationBatch;
use medulla_protocol_types::mutation_batch::MutationOperation;
use medulla_protocol_types::mutation_batch::MutationStateDescriptor;
use medulla_protocol_types::protocol::Method;
use medulla_server_api::api::persistence::PersistenceBackend;

use super::digest::principal_fingerprint;
use medulla_kernel::kernel::persistence::ENGINE_LEDGER_PRINCIPAL;
use medulla_server_request_context::batch_compile::canonical::{
    domain_for, lower_canonical_operation, surface_for,
};
use medulla_server_request_context::batch_compile::terminal_outcome::lower_terminal_outcome_extensions;

pub mod engine_events;
mod finish_helpers;
pub mod graph_source_dirty;
pub mod relower;
use finish_helpers::{compiled_outbox, compiled_scope_identity, events_of_writes};

/// The scope's authoritative version, read without touching the serving projection.
///
/// [`authoritative_graph_version`] accounts a durable commit the projection missed, which
/// WRITES the projection: a caller that does not hold the graph lock may run it between a
/// writer's durable commit and its publication, and a reader then sees the version of a
/// commit with the content of the one before. A caller that only compares or reports the
/// version, and holds no lock, reads it here.
pub async fn read_authoritative_graph_version(
    persistence: &Arc<dyn PersistenceBackend>,
    graph_fname: &str,
    core: &GraphCore,
) -> Result<u64, String> {
    let projected_version = core.version();
    match persistence.read_mutation_graph_version(graph_fname).await? {
        Some(version) => Ok(version),
        None if projected_version == 0 => Ok(0),
        None => Err(format!(
            "authoritative graph version is missing while the serving projection is at {projected_version}"
        )),
    }
}

/// [`authoritative_graph_version`] for a caller that does not already hold the graph lane: a
/// background worker stamping a write from the authoritative version. The accounting read
/// writes the projection, so it takes the lane first and never runs between a writer's
/// durable commit and its publication. The lane is released before this returns; the caller
/// stamps with the value and commits through the ordinary path, which takes the lane itself.
/// `graph` is the logical name (the lane's key); the durable read uses its sanitized file name.
pub async fn locked_authoritative_graph_version(
    persistence: &Arc<dyn PersistenceBackend>,
    graph: &str,
    core: &GraphCore,
) -> Result<u64, String> {
    let _lane = medulla_server_request_context::routed_write_coalescer::lock_graph(graph).await;
    authoritative_graph_version(persistence, &medulla_kernel::persist::sanitize(graph), core).await
}

/// Publish a durable commit made WITHOUT a receipt (a maintenance batch whose writer returns
/// none) at the version it made authoritative. THE CALLER HOLDS THE GRAPH LOCK and has just
/// committed: the durable version is re-read and the serving projection is brought to exactly
/// it, never past it. A missing durable version row publishes the next version, as before.
pub async fn publish_committed_version(
    persistence: &Arc<dyn PersistenceBackend>,
    graph_fname: &str,
    core: &GraphCore,
) {
    match persistence.read_mutation_graph_version(graph_fname).await {
        Ok(Some(version)) => {
            core.mark_dirty_at(version);
        }
        _ => core.mark_dirty(),
    }
}

/// Publish a successful write that named no version of the graph: it either committed one that
/// nobody published, or it wrote to another store and the graph stands where it stood
/// (MEDULLA-DURABLE-KERNEL-R031.6). The stored version is read under the graph lane and the
/// serving projection is brought to it, never past it. Only a graph without a store counts.
///
/// A replicated apply takes no lane: the writer that proposed the entry may hold it.
pub async fn publish_unnamed_write(
    persistence: Option<&Arc<dyn PersistenceBackend>>,
    graph: &str,
    core: &GraphCore,
) {
    let Some(persistence) = persistence else {
        core.mark_dirty();
        return;
    };
    // The write is stored. A request that ends while it waits for the lane keeps no old answer.
    core.note_unversioned_change();
    let _lane = if medulla_kernel::kernel::dispatch_support::is_replicated_apply() {
        None
    } else {
        Some(medulla_server_request_context::routed_write_coalescer::lock_graph(graph).await)
    };
    let fname = medulla_kernel::persist::sanitize(graph);
    if let Ok(Some(version)) = persistence.read_mutation_graph_version(&fname).await {
        core.account_durable_version(version);
    }
    core.note_unversioned_change();
}

/// Commit one capacity-ledger mutation of `graph` and publish it. The commit admits a
/// maintenance batch in the graph's scope, so it runs under the graph lane and the serving
/// projection is brought to the version the batch made authoritative before the lane is
/// released. Publishing at an unchanged version (a replayed or refused lease) is a no-op
/// apart from retiring caches. A graph that is not resident has no projection to publish.
pub async fn commit_capacity_lease_published(
    state: &Arc<tokio::sync::RwLock<medulla_server_api::state::ServerState>>,
    persistence: &Arc<dyn PersistenceBackend>,
    graph: &str,
    method: medulla_protocol_types::protocol::Method,
) -> Result<Vec<u8>, String> {
    let core = state
        .read()
        .await
        .registry
        .get(graph)
        .map(|entry| Arc::clone(&entry.core));
    commit_capacity_lease_publishing(persistence, graph, core.as_deref(), method).await
}

/// [`commit_capacity_lease_published`] for a caller that already holds the graph's core.
pub async fn commit_capacity_lease_publishing(
    persistence: &Arc<dyn PersistenceBackend>,
    graph: &str,
    core: Option<&GraphCore>,
    method: medulla_protocol_types::protocol::Method,
) -> Result<Vec<u8>, String> {
    let fname = medulla_kernel::persist::sanitize(graph);
    let _lane = medulla_server_request_context::routed_write_coalescer::lock_graph(graph).await;
    let receipt = persistence.commit_capacity_lease(&fname, method).await?;
    if let Some(core) = core {
        publish_committed_version(persistence, &fname, core).await;
    }
    Ok(receipt)
}

/// Resolve the current graph version without treating RAM as a substitute for a
/// missing durable authority. THE CALLER HOLDS THE GRAPH LOCK: accounting a durable
/// commit writes the projection (see [`read_authoritative_graph_version`] for the read
/// that does not). Version zero is the sole implicit bootstrap state;
/// once RAM has advanced, the durable version row must exist. A durable version
/// ahead of RAM is accounted into the serving projection; RAM ahead of the
/// durable version is refused.
pub async fn authoritative_graph_version(
    persistence: &Arc<dyn PersistenceBackend>,
    graph_fname: &str,
    core: &GraphCore,
) -> Result<u64, String> {
    let projected_version = core.version();
    match persistence.read_mutation_graph_version(graph_fname).await? {
        Some(version) if version == projected_version => Ok(version),
        // A durable commit in this scope that the serving projection did not
        // account (MEDULLA-DURABLE-KERNEL-R031.2): bring the projection up to the
        // authority before anything stamps a version from it.
        Some(version) if version > projected_version => {
            core.account_durable_version(version);
            Ok(version)
        }
        Some(version) => Err(format!(
            "{}: authoritative graph version {version} does not match the serving projection {projected_version}",
            medulla_method_contract::contract::ServerErrorCode::ServingProjectionAhead.as_str()
        )),
        None if projected_version == 0 => Ok(0),
        None => Err(format!(
            "authoritative graph version is missing while the serving projection is at {projected_version}"
        )),
    }
}

/// Fields known by a mutation surface after authz/placement/OCC planning.
///
/// # The one principal rule every batch this module compiles obeys
///
/// `MutationEnvelope`'s serving principal is **the principal the committing
/// ledger requires**, and the verified caller ALWAYS travels separately, as the
/// `actor` header of the batch's outbox row AND as the envelope's own
/// `authority.actor`, which is inside the stable replay identity. There is no field whose meaning
/// changes with the batch: [`CompileBatch::principal`] is always the verified
/// caller, the outbox `actor` header is always its fingerprint, and
/// `context.principal` is always the committing ledger's own requirement.
///
/// Two ledgers commit the batches this module builds, and they require
/// different principals because they are different authorities:
///
/// * a **store-authoritative** domain ([`DurabilityDomain::forbidden_in_graph_scope`]
///   — KV, blob, time-series, analytics-job, semantic-index) commits into a
///   kernel-owned owner store. One physical file serves ONE bound scope under
///   ONE principal, and `medulla_transaction::AdmittedMutation::owner_rows` refuses
///   any batch naming another (`owner.principal() != batch.serving_principal()`).
///   That principal is this engine's bound serving principal,
///   `store_authority::ENGINE_PRINCIPAL` — the only principal
///   `EngineScopeAuthority` mints a grant for. Stamping the caller's fingerprint
///   instead made every served KV/blob/time-series/job batch write fail at
///   runtime with "owner write capability does not match admitted batch".
/// * every **other** domain commits through the graph kernel or a ledger-only
///   coordinator, neither of which is an owner store; both key replay ownership
///   on the caller, so the caller's fingerprint IS what those ledgers require
///   (`handlers/txn.rs`, `handlers/admin.rs`, `wire/mod.rs`, `raft/store.rs`,
///   `dispatch/graph_pipeline.rs` all compare it -- through the ONE checked
///   accessor `MutationBatchRecord::committing_actor`, never a private
///   re-derivation).
///
/// This is the same rule C1 applied inside `medulla-statechart` and `medulla-jobs`: the
/// ledger principal is the serving principal, and per-instance attribution moves
/// to the outbox `actor` header. The persisted image's own `actor` field, where a
/// domain has one, is untouched.
pub struct CompileBatch<'a> {
    pub batch_id: &'a str,
    pub request_id: u64,
    /// The VERIFIED transport nonce when this request carried one, `None` when
    /// the attempt nonce is server-minted.
    ///
    /// `NonceReplayKey` is the ATTEMPT identity: the same nonce is rejected, a
    /// fresh nonce over the same stable operation replays. A caller may not
    /// choose it -- a caller-pinned value would let a caller make its own retry
    /// undeliverable, and the caller's stable retry identity is
    /// `idempotency_key`, which it does supply. The one nonce that travels from
    /// outside is the request envelope's, which the request boundary has already
    /// verified under the MAC; carrying it here is what lets the kernel's
    /// `mutation_replay_nonces` rows be the SINGLE anti-replay authority for a
    /// mutation, instead of the per-node `RedbReplayLedger` deciding the same
    /// question a second time.
    pub attempt_nonce: Option<medulla_method_contract::contract::Nonce>,
    /// The verified caller. Never written to a durable row raw: it is
    /// fingerprinted into the outbox `actor` header and into the envelope's
    /// `authority.actor`, which is what the stable replay identity compares.
    /// See the type's own docs.
    pub principal: Option<&'a str>,
    pub tenant: &'a str,
    pub graph: &'a str,
    pub placement_epoch: u64,
    pub idempotency_key: &'a str,
    pub expected_graph_version: Option<u64>,
    pub fencing_token: Option<u64>,
    pub created_at_ms: u64,
    pub default_surface: MutationSurface,
    /// Optional authenticated staged material used by runtime-result mutations.
    pub authoritative_state: Option<MutationStateDescriptor>,
    /// Who writes this batch: only a [`StatusWriter::Caller`] write is checked for
    /// `editStatus` (MEDULLA-DECISION-ENGINE-R173.8).
    pub status_writer: medulla_types::edit_machine::StatusWriter,
}

/// Compile an ordered engine write-set into the universal durable unit.
pub fn compile_methods(
    ctx: CompileBatch<'_>,
    methods: Vec<Method>,
) -> Result<MutationBatch, String> {
    compile_methods_with_outbox(ctx, methods, Vec::new())
}

/// Compile a graph write and its additional durable intentions together.
/// The caller supplies the intents before `finish_batch` mints the canonical
/// envelope, so its payload digest covers both operations and outbox bytes.
pub fn compile_methods_with_outbox(
    ctx: CompileBatch<'_>,
    methods: Vec<Method>,
    additional_outbox: Vec<MutationOutboxIntent>,
) -> Result<MutationBatch, String> {
    compile_methods_with_source_dirty(ctx, methods, additional_outbox, SourceDirtyBasis::Methods)
}

pub use engine_events::require_engine_events;
pub use graph_source_dirty::{recorded_source_dirty_input, SourceDirtyBasis};
pub use relower::{
    lowered_from, replace_methods, replace_with_committed, replace_with_rows,
    submitted_payload_digest,
};

/// [`compile_methods_with_outbox`] with the commit's node row delta named, so the
/// graph-source dirty wakeup is derived from the rows the commit writes rather than from the
/// shape of the method that asked for the write (MEDULLA-MEDIA-VOCAB-R001.102.2).
pub fn compile_methods_with_source_dirty(
    ctx: CompileBatch<'_>,
    methods: Vec<Method>,
    additional_outbox: Vec<MutationOutboxIntent>,
    source_dirty: SourceDirtyBasis<'_>,
) -> Result<MutationBatch, String> {
    // MEDULLA-DECISION-ENGINE-R173.8: a caller's write of `editStatus` is refused before
    // any operation is compiled.
    medulla_server_request_context::mutation_batch::edit_status::refuse_direct_edit_status_all(
        &methods,
        ctx.status_writer,
    )?;
    // MEDULLA-IDENTITY-R023.9: typed principal metadata is admitted, owner-stamped and
    // refused here, before any operation is compiled or committed.
    let methods = medulla_server_request_context::mutation_batch::identity_metadata::admit_all(
        methods,
        &medulla_server_request_context::mutation_batch::identity_metadata::MetadataCaller {
            principal: ctx.principal,
            tenant: ctx.tenant,
        },
    )
    .map_err(|refusal| refusal.to_string())?;
    // MEDULLA-IDENTITY-R760.6: a node of a batch carries the writer's tenant. A writer that
    // owns its rows has named itself on them before they are compiled.
    let methods = medulla_server_request_context::mutation_batch::node_stamp::stamp_all(
        methods,
        &medulla_server_request_context::mutation_batch::node_stamp::NodeWriter {
            principal: ctx.principal,
            tenant: ctx.tenant,
            owner: medulla_server_request_context::mutation_batch::node_stamp::OwnerStamp::Never,
        },
    );
    let (methods, mut terminal_outbox) = lower_terminal_outcome_extensions(ctx.batch_id, methods)?;
    // MEDULLA-FINANCE-PRIMITIVES-R011.2.1, MEDULLA-DECISION-ENGINE-R073.6: the outbox fact of an
    // alert, a memory event or a flag is built here, from the very method that commits its
    // node, so both share one batch.
    terminal_outbox.extend(events_of_writes(&methods)?);
    terminal_outbox.extend(additional_outbox);
    #[cfg(feature = "epistemic-tms")]
    let reasoning_events =
        medulla_epistemic::ReasoningProjectionWakeup::events_for_methods(&methods);
    let semantic_source_dirty_input = graph_source_dirty::graph_source_dirty_input(
        ctx.tenant,
        ctx.graph,
        &methods,
        &source_dirty,
    );
    let state_backed = ctx.authoritative_state.is_some();
    let operations = methods
        .into_iter()
        .enumerate()
        .map(|(ordinal, method)| {
            let surface = surface_for(&method).unwrap_or(ctx.default_surface);
            let domain = domain_for(&method, surface);
            let method = if state_backed {
                opaque_state_operation(&method)?
            } else {
                lower_canonical_operation(method)
            };
            Ok::<_, String>(MutationOperation {
                ordinal: ordinal as u32,
                surface,
                domain,
                method,
            })
        })
        .collect::<Result<Vec<_>, _>>()?;
    let graph_scope = derive_compiled_methods_scope(&operations)?;
    finish_batch(
        ctx,
        operations,
        graph_scope,
        CompiledOutbox {
            extra: terminal_outbox,
            semantic_source_dirty_input,
            #[cfg(feature = "epistemic-tms")]
            reasoning_events,
        },
        None,
    )
}

/// The scope every batch [`compile_methods`] builds commits under, derived from
/// the operations rather than assumed.
///
/// Every `compile_methods` caller (`commit_work_item`, `commit_lifecycle`,
/// `commit_internal_graph_methods`, `mutation.rs`'s gateway commits) commits
/// through `PersistenceBackend::commit_mutation_batch{,_state}`, which the redb
/// backend routes to `commit_mutation_batch_inner`'s `mutation_batch_graph_name`
/// -- and that fails closed on anything but `MutationScope::Graph`, regardless of
/// the per-operation `domain` tag. WorkItem/Lifecycle methods are tagged
/// `ControlPlane`/`Lifecycle`, domains that MAY own a native scope, yet still
/// physically commit into the target graph's own redb file; that is why the scope
/// is a property of the commit ROUTE, and this compiler has exactly one.
///
/// So the derived answer is the graph scope, and the derivation's whole job is to
/// REFUSE -- here, by name -- a method whose authority is its own store. Such a
/// method has no route through this compiler at all: a native scope would die in
/// `mutation_batch_graph_name` with "mutation batch is not graph-scoped" after the
/// caller already believed the write was compiled, and a graph scope dies in
/// `MutationBatch::validate` with a message that names no method. Neither is a
/// diagnosis. A store-authoritative method must be compiled by
/// [`compile_opaque_method`], whose caller commits it through its own store.
fn derive_compiled_methods_scope(operations: &[MutationOperation]) -> Result<bool, String> {
    match operations
        .iter()
        .find(|operation| operation.domain.forbidden_in_graph_scope())
    {
        Some(operation) => Err(format!(
            "graph-routed compiler cannot compile operation {} classified into the \
             store-authoritative domain '{}': its authoritative state and version counter \
             live in that store, so it has no graph-committed route -- compile it through \
             its own store's compiler instead",
            operation.ordinal,
            operation.domain.canonical_name(),
        )),
        None => Ok(true),
    }
}

/// Compile one payload-bearing surface operation as an opaque digest. SQL catalog
/// statements and other independently-staged domains must retain a canonical
/// status/idempotency/outbox record without persisting query text, bound parameters,
/// repository paths, document bodies, or caller identifiers.
pub fn compile_opaque_method(
    ctx: CompileBatch<'_>,
    method: &Method,
    surface: MutationSurface,
    domain: DurabilityDomain,
    event_type: &str,
) -> Result<MutationBatch, String> {
    compile_opaque_method_in_scope(ctx, method, surface, domain, event_type, None)
}

/// [`compile_opaque_method`] for a caller whose target store is bound to a FIXED
/// native scope, which the compiled batch must name EXACTLY.
///
/// The derived form is right for every per-caller store, and wrong for a single
/// process-wide native one: `medulla_jobs::JobStore` binds `analytics_job_scope_identity()`
/// once at `open()`, so a batch carrying a caller-derived tenant/resource (and the
/// generic `COMPILED_BATCH_INCARNATION`) is refused by
/// `PhysicalWriteCapability::verify_scope` with "mutation capability does not serve
/// this scope" -- on EVERY call, which is why no `Method::AnalyticsJob` could commit
/// through the wire at all. Per-caller isolation for that store is enforced where it
/// belongs, by `authority.owns(tenant, actor)` on the job row itself, not by the
/// physical scope identity of a store that has exactly one.
pub fn compile_opaque_method_in_scope(
    ctx: CompileBatch<'_>,
    method: &Method,
    surface: MutationSurface,
    domain: DurabilityDomain,
    event_type: &str,
    scope_override: Option<MutationScopeIdentity>,
) -> Result<MutationBatch, String> {
    let encoded = rmp_serde::to_vec_named(method).map_err(|e| e.to_string())?;
    let input_digest: [u8; 32] = Sha256::digest(&encoded).into();
    let operation = MutationOperation {
        ordinal: 0,
        surface,
        domain,
        method: Method::ApplyMutation {
            event_type: event_type.to_string(),
            query: format!("sha256:{}", hex::encode(input_digest)),
            idempotency_key: None,
        },
    };
    // Unlike `compile_methods`, this compiler's callers span both the
    // graph-routed kernel and genuinely native stores committed independently
    // of it (for example the blob CAS's `commit_native_batch`, which never
    // touches `commit_mutation_batch_inner`). The caller-supplied `domain` is
    // authoritative for which one applies: a graph domain always means the
    // graph kernel, so mirror `DurabilityDomain::requires_native_scope` here: an
    // "either" domain (lifecycle/control-plane/cross-modal/multi-graph) belongs
    // in the graph scope, since that is the route these callers commit through.
    let graph_scope = !domain.requires_native_scope();
    finish_batch(
        ctx,
        vec![operation],
        graph_scope,
        CompiledOutbox {
            extra: Vec::new(),
            semantic_source_dirty_input: (domain == DurabilityDomain::SqlCatalog).then_some(
                medulla_index_types::semantic_index::SemanticDigest::from_bytes(input_digest),
            ),
            #[cfg(feature = "epistemic-tms")]
            reasoning_events: vec![medulla_epistemic::IncrementalReasoningEvent::InvalidateAll],
        },
        scope_override,
    )
}

/// Compile the closed SQL source append before issuing its bound envelope.
/// The owner consumes the exact typed method; only digests enter wakeup metadata.
/// Generic opaque callers retain their original ApplyMutation representation.
#[cfg(feature = "query")]
pub fn compile_sql_source_batch(
    ctx: CompileBatch<'_>,
    request: medulla_protocol_contracts::storage_wire::SqlSourceBatchRequest,
) -> Result<MutationBatch, String> {
    if ctx.authoritative_state.is_some() {
        return Err("SQL source append cannot use authoritative graph state".into());
    }
    let batch_digest = request.canonical_digests()?.batch_digest;
    let operation = MutationOperation {
        ordinal: 0,
        surface: MutationSurface::Query,
        domain: DurabilityDomain::SqlCatalog,
        method: Method::SqlSourceBatch { batch: request },
    };
    finish_batch(
        ctx,
        vec![operation],
        false,
        CompiledOutbox {
            extra: Vec::new(),
            semantic_source_dirty_input: Some(
                medulla_index_types::semantic_index::SemanticDigest::from_bytes(
                    *batch_digest.as_bytes(),
                ),
            ),
            #[cfg(feature = "epistemic-tms")]
            reasoning_events: vec![medulla_epistemic::IncrementalReasoningEvent::InvalidateAll],
        },
        None,
    )
}

#[cfg(all(test, feature = "query"))]
mod sql_source_tests;

/// Compile a coordinator operation already represented by a SHA-256 digest.  This
/// is the binding used for encrypted private recovery material: only the digest is
/// retained in the canonical batch/outbox, while ciphertext is stored out-of-line
/// by the coordinator's native transaction.
pub fn compile_opaque_digest(
    ctx: CompileBatch<'_>,
    digest: &str,
    surface: MutationSurface,
    domain: DurabilityDomain,
    event_type: &str,
) -> Result<MutationBatch, String> {
    if digest.len() != 64 || !digest.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Err(
            "opaque coordinator digest must be a 64-character SHA-256 hex value".to_string(),
        );
    }
    let operation = MutationOperation {
        ordinal: 0,
        surface,
        domain,
        method: Method::ApplyMutation {
            event_type: event_type.to_string(),
            query: format!("sha256:{}", digest.to_ascii_lowercase()),
            idempotency_key: None,
        },
    };
    // Same reasoning as `compile_opaque_method`: the caller-supplied `domain`
    // decides whether this reaches the graph kernel or a native store.
    let graph_scope = !domain.requires_native_scope();
    finish_batch(
        ctx,
        vec![operation],
        graph_scope,
        CompiledOutbox {
            extra: Vec::new(),
            semantic_source_dirty_input: None,
            #[cfg(feature = "epistemic-tms")]
            reasoning_events: vec![medulla_epistemic::IncrementalReasoningEvent::InvalidateAll],
        },
        None,
    )
}

/// Compile a cross-modal coordinator record. A digest-only operation/manifest binds
/// graph methods and vector/blob/time-series payloads into idempotency and outbox
/// identity without copying those potentially sensitive values into coordinator
/// metadata; authoritative rows remain the recovery source.
pub fn compile_crossmodal(
    ctx: CompileBatch<'_>,
    modality_payload: &[u8],
    graph_method_count: usize,
    vector_count: usize,
    blob_ref_count: usize,
    measurement_count: usize,
) -> Result<MutationBatch, String> {
    use sha2::{Digest, Sha256};
    let digest = hex::encode(Sha256::digest(modality_payload));
    let operation = MutationOperation {
        ordinal: 0,
        surface: MutationSurface::Transaction,
        domain: DurabilityDomain::CrossModal,
        method: Method::ApplyMutation {
            event_type: "crossmodal_operation".to_string(),
            query: format!("sha256:{digest}"),
            idempotency_key: None,
        },
    };
    // Always graph-scoped: `compile_crossmodal` hardcodes `DurabilityDomain::
    // CrossModal` and its record is committed via `PersistenceBackend::
    // commit_mutation_batch_crossmodal`, which routes to the same
    // graph-routed `commit_mutation_batch_inner` kernel as `compile_methods`.
    let batch_id = ctx.batch_id.to_string();
    let manifest = serde_json::json!({
        "schema": "epistemic.crossmodal.manifest.v1",
        "payload_sha256": digest,
        "graph_methods": graph_method_count,
        "vectors": vector_count,
        "blob_refs": blob_ref_count,
        "measurements": measurement_count,
    });
    // The manifest intent is an INPUT, not something pushed onto the finished
    // batch: the envelope's canonical payload digest covers the outbox, so an
    // intent appended after the mint would leave the envelope under-covering its
    // own body -- which `MutationBatch::validate` now refuses.
    finish_batch(
        ctx,
        vec![operation],
        true,
        CompiledOutbox {
            extra: vec![MutationOutboxIntent {
                topic: "engine.crossmodal.committed".to_string(),
                key: batch_id,
                payload: rmp_serde::to_vec_named(&manifest).map_err(|e| e.to_string())?,
                headers: BTreeMap::new(),
            }],
            semantic_source_dirty_input: None,
            #[cfg(feature = "epistemic-tms")]
            reasoning_events: vec![medulla_epistemic::IncrementalReasoningEvent::InvalidateAll],
        },
        None,
    )
}

/// The projection wake-up payload for one batch's operations.
///
/// It replaces `install_reasoning_wakeup`, which rewrote the finished batch's
/// outbox payload in place. That is now unreachable by construction: the
/// envelope's canonical payload digest covers the outbox, so the payload has to
/// be final before the envelope is minted, and this computes it there.
#[cfg(feature = "epistemic-tms")]
fn reasoning_wakeup_payload(
    operations: &[MutationOperation],
    events: Vec<medulla_epistemic::IncrementalReasoningEvent>,
    state_backed: bool,
) -> Result<Vec<u8>, String> {
    // The consumer checks the digest with the same encoding over the committed operations.
    let encoded = medulla_kernel::projection_wakeup::canonical_operations_bytes(operations)?;
    let digest = hex::encode(Sha256::digest(encoded));
    // A state-backed batch commits opaque receipts, from which the consumer
    // cannot re-derive events: its notice stays inline. Every other batch's
    // events are exactly those of its committed operations, so its notice is
    // bounded and references the batch past the inline cap.
    let wakeup = if state_backed {
        medulla_epistemic::ReasoningProjectionWakeup::new(operations.len(), digest, events)?
    } else {
        medulla_epistemic::ReasoningProjectionWakeup::bounded(operations.len(), digest, events)?
    };
    rmp_serde::to_vec_named(&wakeup).map_err(|error| error.to_string())
}

/// Compile the universal `MutationScopeIdentity`/`VersionExpectation` pair shared
/// by every batch this module builds.
///
/// `graph_scope`: true builds `MutationScopeIdentity::graph(..)` with
/// `VersionExpectation::Graph(_)`; false builds `MutationScopeIdentity::native(..)`
/// (domain taken from the first compiled operation) with
/// `VersionExpectation::Native(_)`. v1's `VersionExpectation` has no "unversioned"
/// arm available to an ordinary tenant (`Unversioned` requires the reserved system
/// tenant, a ControlPlane/Lifecycle native domain, AND a verified capability --
/// see `validate_version_expectation`), so every caller of this module must supply
/// its actual observed version through `CompileBatch::expected_graph_version`
/// rather than `None`; `finish_batch` fails closed instead of inventing one.
/// Everything a compiled batch's outbox carries beyond its projection wake-up.
///
/// It is an INPUT to [`finish_batch`], not something a caller appends
/// afterwards. The envelope's canonical payload digest covers the outbox, and
/// `MutationBatch::validate` re-checks that it covers THIS batch, so an intent
/// pushed after the mint is refused at admission. Passing the intents in is the
/// construction that makes that unreachable.
#[derive(Default)]
pub(crate) struct CompiledOutbox {
    /// Intents appended after the projection wake-up, in order.
    pub extra: Vec<MutationOutboxIntent>,
    /// Stable SQL operation input used to build a typed source-dirty intent
    /// after [`finish_batch`] has constructed the canonical native identity.
    pub semantic_source_dirty_input: Option<medulla_index_types::semantic_index::SemanticDigest>,
    /// The reasoning wake-up events the projection intent's payload encodes.
    /// Empty means the plain digest-only summary.
    #[cfg(feature = "epistemic-tms")]
    pub reasoning_events: Vec<medulla_epistemic::IncrementalReasoningEvent>,
}

/// `scope_override` names the EXACT scope identity this batch must commit under,
/// for a caller whose target store is bound to a FIXED native scope rather than
/// one derived from the caller's own tenant/resource. When it is `None` the
/// identity is derived from `ctx.tenant`/`ctx.graph` as before.
///
/// Deriving is right for every per-caller store (KV, blob, SQL catalog, a graph
/// shard): those really are opened per tenant/resource. It is WRONG for a single
/// process-wide native store -- `medulla_jobs::JobStore` is the one such caller --
/// whose owner scope is bound once at `open()` to `analytics_job_scope_identity()`
/// and whose `PhysicalWriteCapability::verify_scope` refuses any batch naming a
/// different identity. See `medulla_handler_jobs::jobs::compile_job_batch`.
fn finish_batch(
    ctx: CompileBatch<'_>,
    operations: Vec<MutationOperation>,
    graph_scope: bool,
    outbox_plan: CompiledOutbox,
    scope_override: Option<MutationScopeIdentity>,
) -> Result<MutationBatch, String> {
    #[cfg(feature = "raft")]
    let (placement_epoch, fencing_token) =
        medulla_kernel::kernel::dispatch_support::replicated_placement_authority()
            .unwrap_or((ctx.placement_epoch, ctx.fencing_token));
    #[cfg(not(feature = "raft"))]
    let (placement_epoch, fencing_token) = (ctx.placement_epoch, ctx.fencing_token);
    // Projection wake-ups need correlation and integrity, not a second copy of node
    // properties, query text, document bodies, or identifiers. Bind the outbox row to
    // the canonical operation list with a digest-only manifest; the authoritative
    // batch/state remains the recovery source.
    //
    // `crate::redb_store` (the durable-row module) is `#[cfg(feature = "redb")]` in
    // lib.rs -- correctly so for most of its content, which genuinely needs the
    // `redb` crate -- but its projection-wakeup encoder is pure serialization +
    // hashing with no redb dependency, and this call site (every `compile_methods`,
    // every backend) carries no cfg of its own. The pure encoder is available
    // in both redb-only and server-only builds, without importing either
    // feature-gated module into the other.
    // The payload is derived from the identity-normalized operations, so it holds nothing that
    // changes with an attempt.
    let identity_operations =
        medulla_protocol_types::mutation_batch::identity_normalized_operations(&operations)?;
    let summary =
        medulla_kernel::projection_wakeup::projection_payload_for_operations(&identity_operations)?;
    // The typed wake-up is computed HERE, before the envelope is minted, rather
    // than installed over the finished batch afterwards: the envelope's
    // canonical payload digest covers the outbox, so a payload rewritten after
    // the mint would leave the envelope covering bytes the batch no longer has.
    #[cfg(feature = "epistemic-tms")]
    let mut outbox_plan = outbox_plan;
    #[cfg(feature = "epistemic-tms")]
    let summary = if outbox_plan.reasoning_events.is_empty() {
        summary
    } else {
        reasoning_wakeup_payload(
            &identity_operations,
            std::mem::take(&mut outbox_plan.reasoning_events),
            ctx.authoritative_state.is_some(),
        )?
    };
    drop(identity_operations);
    let scope_digest = finish_helpers::scope_digest(ctx.tenant, ctx.graph);
    let actor =
        principal_fingerprint(ctx.principal.ok_or_else(|| {
            "durable mutation authority requires a verified principal".to_string()
        })?)?;
    // One rule, no per-domain arm: the batch context principal is the serving
    // principal every kernel-owned store in this process is bound under, and
    // the verified caller is the outbox `actor` header.
    //
    // RF-RULING-004's application note (2026-09-06) made this uniform. The
    // per-domain form it replaced answered "caller" for graph-scoped batches and
    // "serving principal" only for store-authoritative ones, which was right
    // while the graph shard was a raw file. Once `graph-N.redb` is a kernel-owned
    // store under `OwnerLayout::GraphShard`, EVERY shard row is an owner row, so
    // a graph batch is admitted through
    // `medulla_transaction::AdmittedMutation::owner_rows` exactly like a KV or blob
    // batch -- and that path accepts only the principal the file's serving scope
    // is bound under. A per-domain answer makes every served graph mutation fail
    // at runtime the moment the shard is cut over.
    //
    // Nothing is lost: the caller is on EVERY batch this module compiles, in the
    // `actor` header, and every replay check that used to compare
    // `context.principal` against a caller now compares that header.
    let principal = ENGINE_LEDGER_PRINCIPAL.to_string();
    reject_reserved_shard_identifiers(ctx.tenant, ctx.graph)?;
    let (identity, version_expectation) =
        compiled_scope_identity(&ctx, &operations, graph_scope, scope_override)?;
    let outbox = compiled_outbox(
        outbox_plan,
        &identity,
        summary,
        &scope_digest,
        &actor,
        ctx.batch_id,
    )?;
    let (operations, outbox) = (
        medulla_protocol_value_rules::mutation_batch::model::batch_list::BatchList::from(
            operations,
        ),
        medulla_protocol_value_rules::mutation_batch::model::batch_list::BatchList::from(outbox),
    );
    let envelope = compiled_envelope(&ctx, &identity, &actor, &principal, &operations, &outbox)?;
    let mut batch = MutationBatch {
        graph_owner_tenant: None,
        schema_version: MUTATION_BATCH_VERSION,
        batch_id: ctx.batch_id.to_string(),
        envelope,
        identity,
        placement_epoch,
        version_expectation,
        fencing_token,
        authoritative_state: ctx.authoritative_state,
        operations,
        outbox,
        created_at_ms: ctx.created_at_ms,
    };
    batch.validate()?;
    batch.mark_record_writes(medulla_kernel::kernel::dispatch_support::record_writes());
    Ok(batch)
}

/// Mint the admission envelope for one compiled batch.
///
/// This is where the four minting rules become code, once, for every entrypoint
/// this module serves:
///
/// * the ATTEMPT nonce is the verified transport nonce when the request carried
///   one and is server-minted otherwise -- never caller-chosen;
/// * the CANONICAL PAYLOAD digest covers the operation content and structurally
///   excludes the OCC expectation, the route and the clock, which is what makes
///   a legitimate retry a replay instead of an `IDEMPOTENCY_CONFLICT`;
/// * the METHOD identity comes from the method catalog computed from the compiled-in
///   descriptor rows, so it cannot be a file read at admission time;
/// * the POLICY epoch is the deployment constant `POLICY_EPOCH`, and the policy
///   digest is computed from the method's own declared policy, so "the policy
///   changed" is a real conflict rather than a nominal one.
fn compiled_envelope(
    ctx: &CompileBatch<'_>,
    identity: &MutationScopeIdentity,
    actor: &str,
    serving_principal: &str,
    operations: &medulla_protocol_value_rules::mutation_batch::model::batch_list::BatchList<
        MutationOperation,
    >,
    outbox: &medulla_protocol_value_rules::mutation_batch::model::batch_list::BatchList<
        MutationOutboxIntent,
    >,
) -> Result<medulla_protocol_types::mutation_batch::MutationEnvelope, String> {
    let content = medulla_protocol_types::mutation_batch::BatchContent {
        operations,
        outbox,
        authoritative_state: ctx.authoritative_state.as_ref(),
    };
    let method = medulla_protocol_types::mutation_batch::batch_method_id(
        operations,
        ctx.authoritative_state.is_some(),
    )?;
    let operation = medulla_protocol_types::mutation_batch::CompiledOperation::for_content(
        identity,
        content,
        method_schema_digest(&method)?,
    )?;
    let mut parts = medulla_protocol_types::mutation_batch::CompiledEnvelope::new(
        medulla_protocol_types::mutation_batch::CompiledScope {
            identity,
            actor,
            serving_principal,
            request_id: ctx.request_id,
            idempotency_key: ctx.idempotency_key,
            nonce: ctx
                .attempt_nonce
                .unwrap_or_else(medulla_method_contract::contract::Nonce::minted),
            now_ms: ctx.created_at_ms,
        },
        operation,
    )?;
    parts.catalog_digest = contract_catalog_digest()?;
    parts.policy_digest = effective_policy_digest(&method, operations)?;
    medulla_protocol_types::mutation_batch::MutationEnvelope::for_compiled_batch(parts)
}

/// The request-schema digest one method's identity binds.
///
/// A method the contract declares gets its catalog row's digest. A reserved
/// batch id -- the shape of a multi-operation or state-backed batch -- has no
/// wire method and therefore no request schema, so its digest frames the
/// reserved id itself rather than pretending a schema exists. The `SchemaId`
/// itself is derived by the one documented rule in
/// `medulla_protocol_types::mutation_batch::method_schema_id`, which the computed catalog also
/// follows, so the two cannot disagree.
fn method_schema_digest(
    method: &medulla_method_contract::contract::MethodId,
) -> Result<medulla_method_contract::contract::Digest256, String> {
    match medulla_capabilities::method_schema(method.as_str()) {
        Some((_, digest)) => Ok(medulla_method_contract::contract::Digest256::from_bytes(
            digest,
        )),
        None => medulla_protocol_types::mutation_batch::reserved_method_schema_digest(method),
    }
}

/// The contract catalog digest every identity minted by this engine binds.
fn contract_catalog_digest() -> Result<medulla_method_contract::contract::Digest256, String> {
    medulla_method_contract::contract::Digest256::parse(
        medulla_capabilities::contract_catalog_digest(),
    )
    .map_err(|_| "the compiled-in contract catalog digest is not a sha256 value".to_string())
}

/// The digest of the policy this batch was admitted under.
///
/// Computed from data that already exists -- the configured policy revision and
/// the method policies `medulla-capabilities` declares for the batch's own operations
/// -- so a policy change moves the identity and conflicts a reused idempotency
/// key, which is what RF-RULING-004 means by "a changed policy conflicts".
pub fn effective_policy_digest(
    method: &medulla_method_contract::contract::MethodId,
    operations: &[MutationOperation],
) -> Result<medulla_method_contract::contract::Digest256, String> {
    let mut folded = medulla_method_contract::contract::Digest256::framed(
        b"eg/effective-policy-methods/v1",
        &[method.as_str().as_bytes()],
    )?;
    for operation in operations {
        let policy = medulla_capabilities::policy(&operation.method);
        folded = medulla_method_contract::contract::Digest256::framed(
            b"eg/effective-policy-method/v1",
            &[
                folded.as_bytes(),
                policy.authz_action.as_bytes(),
                &[u8::from(policy.mutates), u8::from(policy.is_durable())],
            ],
        )?;
    }
    medulla_method_contract::contract::Digest256::framed(
        b"eg/effective-policy/v1",
        &[
            policy_revision().as_bytes(),
            folded.as_bytes(),
            &medulla_protocol_types::mutation_batch::POLICY_EPOCH.to_be_bytes(),
        ],
    )
}

/// The deployment's configured policy revision, or the documented constant a
/// deployment that configured none carries.
///
/// It is inside the replay identity, so a deployment that later configures a
/// real revision correctly conflicts a key minted under the unset one rather
/// than silently replaying an operation decided under a different policy.
fn policy_revision() -> String {
    std::env::var("MEDULLA_POLICY_VERSION")
        .ok()
        .filter(|value| !value.trim().is_empty())
        .unwrap_or_else(|| {
            medulla_protocol_types::mutation_batch::UNSET_POLICY_REVISION.to_string()
        })
}

/// Refuse the two reserved shard identifiers to a request-boundary caller.
///
/// RF-RULING-004 application note 2 makes a graph-shard scope
/// `(GRAPH_SHARD_TENANT, graph, incarnation)`, and note 1 reserves
/// `GRAPH_SHARD_CONTROL_GRAPH` for the shard file's own file-wide rows. Both are
/// scope-identity components, so a caller able to name either could compile a
/// batch whose identity COLLIDES with the shard's own — taking the shard's OCC
/// counter and fence, or writing under its control scope.
///
/// Checked here because this is the one place a caller-supplied tenant and graph
/// become a `MutationScopeIdentity`. `redb_store::reject_reserved_graph` guards
/// the durable chokepoints below for the graph half; nothing below this point
/// ever sees the tenant, which is why the tenant half can only be caught here.
fn reject_reserved_shard_identifiers(tenant: &str, graph: &str) -> Result<(), String> {
    use medulla_types::tenant_identity::{
        tenant_scope_of, GRAPH_SHARD_CONTROL_GRAPH, GRAPH_SHARD_TENANT,
    };
    // A served request carries the scope of its tenant, an internal one the plain name.
    if tenant == GRAPH_SHARD_TENANT || tenant == tenant_scope_of(GRAPH_SHARD_TENANT) {
        return Err(
            "'__shard__' is the graph shard's reserved scope tenant and cannot be a caller tenant"
                .to_string(),
        );
    }
    if graph == GRAPH_SHARD_CONTROL_GRAPH {
        return Err(
            "'__shard_control__' is the shard's reserved control scope and cannot be a caller graph"
                .to_string(),
        );
    }
    Ok(())
}

/// State-backed commits deliberately retain no caller payload, repository path,
/// query text, document body, or identifiers from the original operation. The
/// authoritative snapshot or row delta is supplied out-of-line and digest-verified; this
/// opaque operation fingerprint is sufficient for idempotency/audit correlation.
///
/// The fingerprint leaves out the engine-assigned `tx_from` of the nodes the operation writes
/// (MEDULLA-DURABLE-KERNEL-R078.1), so every attempt of one operation has one fingerprint.
fn opaque_state_operation(method: &Method) -> Result<Method, String> {
    use sha2::{Digest, Sha256};
    let content = medulla_protocol_types::mutation_batch::without_node_transaction_time(method)?;
    let encoded = rmp_serde::to_vec_named(content.as_ref()).map_err(|e| e.to_string())?;
    Ok(Method::ApplyMutation {
        event_type: "authoritative_state_operation".to_string(),
        query: format!("sha256:{}", hex::encode(Sha256::digest(encoded))),
        idempotency_key: None,
    })
}

/// The operation [`compile_methods`] records for a state-backed `method` of a verified writer:
/// the writer's stamps are part of it, so a replay check compares against this and never against
/// the digest of the bare method.
pub fn recorded_state_operation(
    method: &Method,
    principal: Option<&str>,
    tenant: &str,
) -> Result<Method, String> {
    use medulla_server_request_context::mutation_batch::node_stamp;
    opaque_state_operation(&node_stamp::stamp_one(
        method.clone(),
        &node_stamp::NodeWriter {
            principal,
            tenant,
            owner: node_stamp::OwnerStamp::Never,
        },
    ))
}

#[cfg(test)]
mod tests {
    use super::finish_helpers::PROJECTION_TOPIC;
    use super::*;

    // spec: MEDULLA-IDENTITY-R777
    #[test]
    fn the_tenant_of_the_shard_is_refused_by_name_and_by_scope() {
        use super::reject_reserved_shard_identifiers as reject;
        use medulla_types::tenant_identity::tenant_scope_of;
        assert!(reject("__shard__", "records").is_err());
        assert!(reject(&tenant_scope_of("__shard__"), "records").is_err());
        assert!(reject("acme", "__shard_control__").is_err());
        assert_eq!(reject(&tenant_scope_of("acme"), "records"), Ok(()));
    }

    fn source_context() -> CompileBatch<'static> {
        CompileBatch {
            status_writer: medulla_types::edit_machine::StatusWriter::Caller,
            batch_id: "repository-index:test-envelope",
            request_id: 41,
            attempt_nonce: None,
            principal: Some("agent:repository-indexer"),
            tenant: "tenant-a",
            graph: "code",
            placement_epoch: 0,
            idempotency_key: "repository-index:test-envelope",
            expected_graph_version: Some(0),
            fencing_token: None,
            created_at_ms: 1,
            default_surface: MutationSurface::Graph,
            authoritative_state: None,
        }
    }

    fn source_method() -> Method {
        Method::AddNode {
            node_id: "blob:source".into(),
            properties_msgpack: rmp_serde::to_vec_named(&serde_json::json!({
                "type": "Blob",
                "content_digest": "sha256:source"
            }))
            .unwrap(),
        }
    }

    fn enrichment_intent() -> MutationOutboxIntent {
        MutationOutboxIntent {
            topic: "repository.enrichment.pending".into(),
            key: "repository-index:test-envelope".into(),
            payload: rmp_serde::to_vec_named(&serde_json::json!({
                "schema_version": 1,
                "source_envelope": "repository-index:test-envelope"
            }))
            .unwrap(),
            headers: BTreeMap::new(),
        }
    }

    fn alert(
        kind: medulla_finance_types::finance_event_envelope::FinanceAlertKind,
        id: &str,
    ) -> Method {
        Method::FinanceAlertRaise {
            envelope: Box::new(
                medulla_finance_types::finance_event_envelope::FinanceAlertEnvelope {
                    event_id: id.into(),
                    kind,
                    listing_id: "NASDAQ:AAPL".into(),
                    occurred_at_unix_nanos: 1_760_000_000_000_000_000,
                    message: "alert".into(),
                },
            ),
        }
    }

    // spec: MEDULLA-FINANCE-PRIMITIVES-R011.2.1
    #[test]
    fn finance_alert_intents_preserve_schema_and_identity() {
        use medulla_finance_types::finance_event_envelope::FinanceAlertKind as Kind;
        for (kind, schema) in [
            (Kind::Price, "finance.alert.price.v1"),
            (Kind::TrendFlip, "finance.alert.trend_flip.v1"),
            (Kind::DcaDue, "finance.alert.dca_due.v1"),
            (Kind::MarginThreshold, "finance.alert.margin_threshold.v1"),
        ] {
            let id = format!("finance.flip:{schema}");
            let batch =
                compile_methods_with_outbox(source_context(), vec![alert(kind, &id)], Vec::new())
                    .unwrap();
            batch.validate().unwrap();
            let intent = batch
                .outbox
                .iter()
                .find(|intent| intent.topic == "finance.events.v1")
                .expect("the alert intent");
            assert_eq!(intent.key, id);
            assert_eq!(
                intent.headers.get("schema").map(String::as_str),
                Some(schema)
            );
            let Method::FinanceAlertRaise { envelope } = alert(kind, &id) else {
                unreachable!()
            };
            assert_eq!(intent.payload, envelope.canonical_msgpack().unwrap());
        }
        let Method::FinanceAlertRaise { mut envelope } = alert(Kind::Price, "bad") else {
            unreachable!()
        };
        envelope.message.clear();
        let refused = compile_methods_with_outbox(
            source_context(),
            vec![Method::FinanceAlertRaise { envelope }],
            Vec::new(),
        )
        .unwrap_err();
        assert!(refused.starts_with("ALERT_ENVELOPE_INVALID"), "{refused}");
    }

    // spec: MEDULLA-TYPED-PACKS-R802.7
    #[test]
    fn a_warning_or_deprecation_flag_commits_with_one_catalog_trust_flag_intent() {
        let flag_batch = |flag: &str| {
            let operations = vec![serde_json::json!({
                "op": "upsert_node",
                "id": format!("trust_flag:t:asset:a:{flag}"),
                "properties": {
                    "type": "cat:TrustFlag", "asset": "asset:a", "principal": "a",
                    "flag": flag, "reason": "because",
                },
            })];
            Method::BatchUpdate {
                operations_msgpack: rmp_serde::to_vec_named(&operations).unwrap(),
            }
        };
        let announced = compile_methods(source_context(), vec![flag_batch("deprecation")]).unwrap();
        let intents: Vec<_> = announced
            .outbox
            .iter()
            .filter(|intent| intent.topic == "catalog.trust_flag")
            .collect();
        assert_eq!(intents.len(), 1);
        assert_eq!(intents[0].key, "trust_flag:t:asset:a:deprecation");
        assert_eq!(intents[0].headers["flag"], "deprecation");
        let endorsed = compile_methods(source_context(), vec![flag_batch("endorsement")]).unwrap();
        assert!(endorsed
            .outbox
            .iter()
            .all(|intent| intent.topic != "catalog.trust_flag"));
    }

    // spec: MEDULLA-IDENTITY-R760.6
    /// A row the engine compiles gets the tenant and no owner, so compiling it changes nothing
    /// about who reads it.
    #[cfg(feature = "security")]
    #[test]
    fn a_compiled_row_names_no_owner_and_keeps_its_readers() {
        let isolation = medulla_isolation::isolation::IsolationLayer::new();
        for (access, read) in [
            (serde_json::json!({}), false),
            (serde_json::json!({"_shared_scope": "org"}), true),
            (serde_json::json!({"_shared_scope": "private"}), false),
        ] {
            let mut row = access.clone();
            row["type"] = "Doc".into();
            let method = Method::AddNode {
                node_id: "doc:1".into(),
                properties_msgpack: rmp_serde::to_vec_named(&row).unwrap(),
            };
            let batch = compile_methods(source_context(), vec![method]).unwrap();
            let Method::AddNode {
                properties_msgpack, ..
            } = &batch.operations[0].method
            else {
                panic!("{:?}", batch.operations[0].method);
            };
            let stored = medulla_types::msgpack::decode_property_value(properties_msgpack).unwrap();
            assert_eq!(stored["tenant"], "tenant-a", "{access}");
            assert!(stored.get("_owner_id").is_none(), "{access}");
            let visibility = medulla_graph_row_rules::rls::row_visibility(properties_msgpack);
            assert_eq!(
                isolation.can_see_row("member", &visibility),
                read,
                "{access}"
            );
        }
    }

    #[test]
    fn source_and_enrichment_intent_share_one_canonical_batch() {
        let intent = enrichment_intent();
        let batch = compile_methods_with_outbox(
            source_context(),
            vec![source_method()],
            vec![intent.clone()],
        )
        .unwrap();
        assert_eq!(batch.operations.len(), 1);
        assert_eq!(batch.outbox.len(), 2);
        assert_eq!(batch.outbox[1], intent);
        batch.validate().unwrap();

        let without_intent = compile_methods(source_context(), vec![source_method()]).unwrap();
        assert_ne!(
            batch.envelope.operation().unwrap().canonical_payload_digest,
            without_intent
                .envelope
                .operation()
                .unwrap()
                .canonical_payload_digest
        );
        let retry = compile_methods_with_outbox(
            source_context(),
            vec![source_method()],
            vec![enrichment_intent()],
        )
        .unwrap();
        assert_eq!(
            batch.envelope.operation().unwrap().canonical_payload_digest,
            retry.envelope.operation().unwrap().canonical_payload_digest
        );
        assert_eq!(batch.outbox, retry.outbox);

        let mut tampered = batch;
        tampered.outbox[1].payload.push(0);
        assert!(tampered.validate().is_err());
    }

    #[test]
    fn empty_extra_outbox_keeps_existing_compiler_output() {
        let original = compile_methods(source_context(), vec![source_method()]).unwrap();
        let explicit =
            compile_methods_with_outbox(source_context(), vec![source_method()], Vec::new())
                .unwrap();
        assert_eq!(
            rmp_serde::to_vec_named(&original.operations).unwrap(),
            rmp_serde::to_vec_named(&explicit.operations).unwrap()
        );
        assert_eq!(original.outbox, explicit.outbox);
        assert_eq!(
            original
                .envelope
                .operation()
                .unwrap()
                .canonical_payload_digest,
            explicit
                .envelope
                .operation()
                .unwrap()
                .canonical_payload_digest
        );
    }

    /// Every way to compile a batch ends in `finish_batch`, whose first event is the wake-up. A
    /// batch without it would leave derived rows fresh for ever: no later event reads its rows.
    ///
    /// Two writes compile nothing here. A finished envelope of a caller is held to these events by
    /// `require_engine_events`. `PersistenceBackend::record_durable` carries no event, and no
    /// served path writes a graph row with it.
    // spec: MEDULLA-INCREMENTAL-VIEWS-R018
    #[test]
    fn every_way_to_compile_a_batch_wakes_the_projection() {
        let opaque = |domain| {
            let surface = MutationSurface::Transaction;
            compile_opaque_method(source_context(), &source_method(), surface, domain, "write")
        };
        let digest = "a".repeat(64);
        let batches = [
            (
                "methods",
                compile_methods(source_context(), vec![source_method()]),
            ),
            (
                "whole graph",
                compile_methods(source_context(), vec![Method::ClearGraph]),
            ),
            (
                "own events",
                compile_methods_with_outbox(
                    source_context(),
                    vec![source_method()],
                    vec![enrichment_intent()],
                ),
            ),
            ("opaque graph", opaque(DurabilityDomain::GraphRows)),
            ("opaque store", opaque(DurabilityDomain::KvStore)),
            (
                "opaque digest",
                compile_opaque_digest(
                    source_context(),
                    &digest,
                    MutationSurface::Transaction,
                    DurabilityDomain::GraphRows,
                    "opaque_write",
                ),
            ),
            (
                "crossmodal",
                compile_crossmodal(source_context(), b"payload", 1, 1, 0, 0),
            ),
        ];
        for (way, batch) in batches {
            let batch = batch.unwrap_or_else(|error| panic!("{way}: {error}"));
            assert_eq!(batch.outbox[0].topic, PROJECTION_TOPIC, "{way}");
            assert!(!batch.outbox[0].payload.is_empty(), "{way}");
        }
    }

    /// What the engine adds to a batch is sealed, and says nothing about which request it is; what
    /// the caller asked for does.
    // spec: MEDULLA-DURABLE-KERNEL-R909.1
    #[test]
    fn a_request_is_identified_by_what_its_caller_sent() {
        let identity = |batch: &MutationBatch| {
            batch.validate().unwrap();
            let envelope = batch.envelope.operation().unwrap();
            envelope.operation_identity().unwrap()
        };
        let schema = medulla_method_contract::contract::Digest256::from_bytes([1; 32]);
        let send = |outbox| {
            compile_methods_with_outbox(source_context(), vec![source_method()], outbox).unwrap()
        };
        let mut today = send(vec![enrichment_intent()]);
        today.reseal_envelope(schema).unwrap();
        let mut tomorrow = today.clone();
        tomorrow.outbox[0].payload.push(0);
        assert!(tomorrow.validate().is_err(), "the seal covers the event");
        tomorrow.reseal_envelope(schema).unwrap();
        assert_eq!(identity(&today), identity(&tomorrow));
        let mut without = send(Vec::new());
        without.reseal_envelope(schema).unwrap();
        assert_ne!(identity(&today), identity(&without));

        let mut posing = enrichment_intent();
        posing.topic = PROJECTION_TOPIC.to_string();
        let refused =
            compile_methods_with_outbox(source_context(), vec![source_method()], vec![posing]);
        assert!(refused.unwrap_err().starts_with("INVALID_ARGUMENT"));
    }

    // spec: MEDULLA-INCREMENTAL-VIEWS-R018
    #[test]
    fn a_batch_that_ends_a_run_wakes_the_projection_beside_its_run_event() {
        let operation = MutationOperation {
            ordinal: 0,
            surface: MutationSurface::Transaction,
            domain: DurabilityDomain::ControlPlane,
            method: Method::RemoveNode {
                node_id: "work:terminal".into(),
            },
        };
        let terminal_event = MutationOutboxIntent {
            topic: medulla_result_types::outcome_bundle::RUN_EVENT_OUTBOX_TOPIC.into(),
            key: "terminal-batch".into(),
            payload: vec![1],
            headers: BTreeMap::new(),
        };
        let batch = finish_batch(
            CompileBatch {
                status_writer: medulla_types::edit_machine::StatusWriter::Caller,
                batch_id: "terminal-batch",
                request_id: 1,
                attempt_nonce: None,
                principal: Some("agent:terminal-test"),
                tenant: "tenant-a",
                graph: "graph-a",
                placement_epoch: 0,
                idempotency_key: "terminal-idempotency",
                expected_graph_version: Some(0),
                fencing_token: None,
                created_at_ms: 1,
                default_surface: MutationSurface::Transaction,
                authoritative_state: None,
            },
            vec![operation],
            true,
            CompiledOutbox {
                extra: vec![terminal_event],
                semantic_source_dirty_input: None,
                #[cfg(feature = "epistemic-tms")]
                reasoning_events: Vec::new(),
            },
            None,
        )
        .expect("terminal outbox should produce a valid batch");

        let topics: Vec<&str> = batch.outbox.iter().map(|i| i.topic.as_str()).collect();
        let run_event = medulla_result_types::outcome_bundle::RUN_EVENT_OUTBOX_TOPIC;
        assert_eq!(topics, ["engine.projection.rebuild", run_event]);
        let actor = principal_fingerprint("agent:terminal-test").unwrap();
        let scope = hex::encode(Sha256::digest(b"tenant-a\0graph-a"));
        for intent in &batch.outbox {
            assert_eq!(intent.headers.get("actor"), Some(&actor));
            assert_eq!(intent.headers.get("scope_sha256"), Some(&scope));
        }
    }
}

#[cfg(test)]
mod interleaving_tests {
    use super::*;
    use medulla_protocol_types::protocol::Method;
    use medulla_server_api::api::persistence::PersistenceBackend;
    use std::sync::atomic::{AtomicU64, Ordering};
    use tokio::sync::Notify;

    /// A persistence stub whose maintenance commit advances the durable scope version and then
    /// parks inside the commit until the test lets it return, so the test decides exactly what
    /// runs between a commit's durable step and its publication.
    struct ParkedCommit {
        durable: AtomicU64,
        committed: Notify,
        proceed: Notify,
        park: bool,
    }

    #[async_trait::async_trait]
    impl PersistenceBackend for ParkedCommit {
        async fn read_mutation_graph_version(
            &self,
            _graph_fname: &str,
        ) -> Result<Option<u64>, String> {
            Ok(Some(self.durable.load(Ordering::SeqCst)))
        }

        async fn commit_capacity_lease(
            &self,
            _graph_fname: &str,
            _method: Method,
        ) -> Result<Vec<u8>, String> {
            self.durable.fetch_add(1, Ordering::SeqCst);
            if self.park {
                self.committed.notify_one();
                self.proceed.notified().await;
            }
            Ok(Vec::new())
        }

        fn shutdown(&self) {}
    }

    fn fake(park: bool) -> Arc<ParkedCommit> {
        Arc::new(ParkedCommit {
            durable: AtomicU64::new(0),
            committed: Notify::new(),
            proceed: Notify::new(),
            park,
        })
    }

    fn remove() -> Method {
        Method::RemoveNode {
            node_id: "x".into(),
        }
    }

    /// A reader that accounts the authoritative version takes the graph lane first. While a
    /// maintenance commit is between its durable step and its publication the reader waits,
    /// so the commit is counted once, at its own version, and never twice.
    // spec: MEDULLA-DURABLE-KERNEL-R031.4
    #[tokio::test]
    async fn an_accounting_reader_cannot_run_between_a_maintenance_commit_and_its_publication() {
        let backend = fake(true);
        let persistence: Arc<dyn PersistenceBackend> = backend.clone();
        let core = Arc::new(GraphCore::new());
        let writer = {
            let (persistence, core) = (persistence.clone(), core.clone());
            tokio::spawn(async move {
                commit_capacity_lease_publishing(&persistence, "g", Some(&*core), remove()).await
            })
        };
        backend.committed.notified().await;
        assert_eq!(backend.durable.load(Ordering::SeqCst), 1);
        assert_eq!(core.version(), 0, "the commit is durable and unpublished");
        let reader = {
            let (persistence, core) = (persistence.clone(), core.clone());
            tokio::spawn(async move {
                let _lane =
                    medulla_server_request_context::routed_write_coalescer::lock_graph("g").await;
                authoritative_graph_version(&persistence, "g", &core).await
            })
        };
        for _ in 0..64 {
            tokio::task::yield_now().await;
        }
        assert!(
            !reader.is_finished(),
            "the accounting reader waits for the graph lane the commit holds"
        );
        backend.proceed.notify_one();
        writer.await.unwrap().expect("the commit succeeds");
        assert_eq!(reader.await.unwrap().expect("the read agrees"), 1);
        assert_eq!(core.version(), 1, "counted once, at the commit's version");
    }

    /// A background worker stamps a write from the authoritative version while a writer
    /// holds the graph lane between its durable commit and its publication. The worker's
    /// accounting read must wait for the lane: it must not advance the serving projection
    /// during the held commit, and the commit is counted once, at its own version, when the
    /// writer publishes. Without the lane the read accounts the durable commit at once, the
    /// projection moves while the writer still holds the lane, and a writer that then counts
    /// "next" lands one version past the authority.
    // spec: MEDULLA-DURABLE-KERNEL-R031.4
    #[tokio::test]
    async fn a_workers_version_read_during_a_held_commit_does_not_advance_the_projection() {
        let backend = fake(true);
        let persistence: Arc<dyn PersistenceBackend> = backend.clone();
        let core = Arc::new(GraphCore::new());
        let writer = {
            let (persistence, core) = (persistence.clone(), core.clone());
            tokio::spawn(async move {
                commit_capacity_lease_publishing(&persistence, "g", Some(&*core), remove()).await
            })
        };
        backend.committed.notified().await;
        assert_eq!(backend.durable.load(Ordering::SeqCst), 1);
        assert_eq!(core.version(), 0, "the commit is durable and unpublished");
        let worker = {
            let (persistence, core) = (persistence.clone(), core.clone());
            tokio::spawn(async move {
                locked_authoritative_graph_version(&persistence, "g", &core).await
            })
        };
        for _ in 0..64 {
            tokio::task::yield_now().await;
        }
        assert!(
            !worker.is_finished(),
            "the worker's read ran while a writer held the lane"
        );
        assert_eq!(
            core.version(),
            0,
            "the worker's read advanced the projection during the held commit"
        );
        backend.proceed.notify_one();
        writer.await.unwrap().expect("the commit succeeds");
        assert_eq!(worker.await.unwrap().expect("the read agrees"), 1);
        assert_eq!(core.version(), 1, "counted once, at the commit's version");
    }

    /// Two maintenance commits one after the other publish versions 1 and 2, each at its own
    /// version; a commit whose durable version the projection already holds changes nothing.
    // spec: MEDULLA-DURABLE-KERNEL-R031.4
    #[tokio::test]
    async fn consecutive_maintenance_commits_publish_each_at_its_version() {
        let backend = fake(false);
        let persistence: Arc<dyn PersistenceBackend> = backend.clone();
        let core = GraphCore::new();
        for expected in 1..=2u64 {
            commit_capacity_lease_publishing(&persistence, "g", Some(&core), remove())
                .await
                .expect("the commit succeeds");
            assert_eq!(core.version(), expected);
        }
        publish_committed_version(&persistence, "g", &core).await;
        assert_eq!(core.version(), 2, "a second publication of 2 stays at 2");
    }

    /// A write that committed no graph version leaves the projection at the stored one, however
    /// often it is repeated, and the next checked write is admitted. One that did commit is
    /// published at its version, and a graph without a store counts its writes itself.
    // spec: MEDULLA-DURABLE-KERNEL-R031.6
    #[tokio::test]
    async fn a_write_that_commits_no_graph_version_leaves_the_next_checked_write_admitted() {
        let backend = fake(false);
        let persistence: Arc<dyn PersistenceBackend> = backend.clone();
        let core = GraphCore::new();
        for _ in 0..2 {
            publish_unnamed_write(Some(&persistence), "g", &core).await;
        }
        assert_eq!(core.version(), 0);
        backend.durable.store(3, Ordering::SeqCst);
        for _ in 0..2 {
            publish_unnamed_write(Some(&persistence), "g", &core).await;
            let read = authoritative_graph_version(&persistence, "g", &core).await;
            assert_eq!(read, Ok(3));
        }
        let unstored = GraphCore::new();
        publish_unnamed_write(None, "g", &unstored).await;
        assert_eq!(unstored.version(), 1);
    }
}
