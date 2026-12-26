//! Durable RF-020 Agent Library entries.
//!
//! The Agent Library is a small native ControlPlane owner file.  The revision
//! table is append-only and the head table is updated beside it in the same
//! admitted mutation as the kernel receipt and outbox row.  That keeps the
//! complete definition history and the serving pointer under one authority;
//! the mutation ledger is used for ordering and replay, not as the definition
//! history itself.

use std::collections::{BTreeMap, HashMap};
use std::path::Path;
use std::sync::Arc;

use parking_lot::Mutex;
use redb::{ReadableTable, ReadableTableMetadata};

use medulla_agent_types::{
    agent_library::AgentLibraryCommittedResult, agent_library::AgentLibraryEntry,
    agent_library::AgentLibraryEntryDraft, agent_library::AgentLibraryMutationContext,
    agent_library::AgentLibraryMutationKind, agent_library::AgentLibraryOutboxEvent,
    agent_library::AgentLibraryPublishRequest, agent_library::AgentLibraryRetireRequest,
    agent_library::AgentLibraryStatusRequest, agent_library::AgentLibraryWriteResult,
    agent_library::AGENT_LIBRARY_OUTBOX_SCHEMA_VERSION,
    agent_library::AGENT_LIBRARY_RESULT_SCHEMA_ID,
};
use medulla_mutation_types::mutation_scope::DurabilityDomain;
use medulla_mutation_types::mutation_scope::MutationOutboxIntent;
use medulla_mutation_types::{mutation::MutationReceipt, mutation::MutationResult};
use medulla_protocol_types::mutation_batch::BatchContent;
use medulla_protocol_types::mutation_batch::CompiledEnvelope;
use medulla_protocol_types::mutation_batch::CompiledOperation;
use medulla_protocol_types::mutation_batch::CompiledScope;
use medulla_protocol_types::mutation_batch::MutationBatch;
use medulla_protocol_types::mutation_batch::MutationEnvelope;
use medulla_protocol_types::mutation_batch::MutationOperation;
use medulla_storage::{OwnedStoreHandle, PhysicalStoreIdentity, ScopedRead, StorageKernel};
use medulla_storage_layout::tables::RecordedOperation;
use medulla_transaction::{AdmittedMutation, AdmittedOwnerWrite, MutationKernel};

use medulla_server_api::api::persistence::BundledStoreSource;

pub mod admission;
pub mod arrivals;
mod batch;
pub mod context;
mod control_rows;
pub mod framing;
mod history;
mod list;
pub mod offered;
#[cfg(test)]
mod open_tests;
mod outbox;
pub mod replay;
mod reward;
mod skill_admission;
mod write;

pub(super) use batch::native_lifecycle_batch;
use history::read_history;

use replay::{receipt_result, record_result, replay_record};
pub use reward::CAPABILITY_REWARD_STALE;

/// Persist-dir file for the EG-owned Agent Library.
pub const AGENT_LIBRARY_FILE: &str = "agent_library.redb";
use medulla_persistence_shardops::durable_stores::AGENT_LIBRARY_PHYSICAL_STORE;
const AGENT_LIBRARY_SCOPE_RESOURCE: &str = "agent-library";
const AGENT_LIBRARY_SCOPE_INCARNATION: &str = "agent-library:v1";
const AGENT_LIBRARY_BOOTSTRAP_TENANT: &str = "agent-library-bootstrap";
const AGENT_LIBRARY_BOOTSTRAP_RESOURCE: &str = "agent-library-bootstrap";
/// The Agent Library entry topic its projection worker subscribes to
/// (MEDULLA-ORCH-VOCAB-R003.6.1).
pub const AGENT_LIBRARY_OUTBOX_TOPIC: &str = "medulla.agent-library.entry.v1";
/// `pub(super)` for [`super::agent_pin_resolution`]: the bound on how deep one
/// pin lookup may scan this layer's history is this layer's own.
pub const MAX_AGENT_LIBRARY_REVISIONS: usize = 16_384;
const MAX_AGENT_LIBRARY_HISTORY_BYTES: usize = 256 * 1024 * 1024;
/// One durable Agent Library owner file. It binds one native ControlPlane
/// serving scope per tenant while sharing the physical tables and mutation
/// kernel, so replay, fencing, and outbox evidence stay tenant-scoped.
pub struct AgentLibraryStore {
    pub(super) kernel: StorageKernel,
    pub(super) mutations: MutationKernel,
    bootstrap: Arc<OwnedStoreHandle<medulla_storage::AgentLibraryOwner>>,
    scopes: Mutex<HashMap<String, Arc<OwnedStoreHandle<medulla_storage::AgentLibraryOwner>>>>,
    serving_principal: String,
    /// How many commits have added outbox rows since this store was opened.
    arrivals: tokio::sync::watch::Sender<u64>,
    /// How many commits this store has made since it was opened.
    commits: std::sync::atomic::AtomicU64,
    /// The pack imports that wait for a commit.
    pub(crate) joined_imports: crate::connector_pack_rows::joined::JoinedImports,
    /// Derived, rebuildable per-process state that callers keep beside the
    /// store (the tool index of `Decide`). Holds no authority and is never
    /// persisted; see [`AgentLibraryStore::derived_slot`].
    derived: Mutex<HashMap<&'static str, Arc<dyn std::any::Any + Send + Sync>>>,
}

impl std::fmt::Debug for AgentLibraryStore {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("AgentLibraryStore")
            .finish_non_exhaustive()
    }
}

impl AgentLibraryStore {
    /// Open or create the kernel-owned Agent Library file and its native scope.
    pub fn open(persist_dir: &str) -> Result<Self, String> {
        let path = Path::new(persist_dir).join(AGENT_LIBRARY_FILE);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|error| error.to_string())?;
        }
        let physical = PhysicalStoreIdentity::new(AGENT_LIBRARY_PHYSICAL_STORE)?;
        // A predecessor file is refused by name inside the open: the storage
        // kernel's lineage registry declares it (X11).
        let kernel = if path.exists() {
            StorageKernel::open_owner::<medulla_storage::AgentLibraryOwner>(&path, physical, None)
        } else {
            StorageKernel::create_owner::<medulla_storage::AgentLibraryOwner>(&path, physical, None)
        }?;
        let (kernel, authority) = kernel.into_read_and_mutation_authority()?;
        let mutations = MutationKernel::new(authority);
        let bootstrap_identity =
            medulla_mutation_types::mutation_scope::MutationScopeIdentity::fixed_native(
                AGENT_LIBRARY_BOOTSTRAP_TENANT,
                DurabilityDomain::ControlPlane,
                AGENT_LIBRARY_BOOTSTRAP_RESOURCE,
                AGENT_LIBRARY_SCOPE_INCARNATION,
            )?;
        let bootstrap = bind_scope(&kernel, &bootstrap_identity)?;
        let serving_principal = bootstrap.principal().to_string();
        mutations.bootstrap_ledger(&bootstrap)?;
        Ok(Self {
            kernel,
            mutations,
            bootstrap,
            scopes: Mutex::new(HashMap::new()),
            serving_principal,
            arrivals: tokio::sync::watch::Sender::new(0),
            commits: Default::default(),
            joined_imports: Default::default(),
            derived: Mutex::new(HashMap::new()),
        })
    }

    /// The derived-state slot `name`, created with `T::default()` on first use.
    ///
    /// The slot lives and dies with this store handle, so a cache kept in it
    /// can never outlive or cross to another library. It is derived state:
    /// nothing in it is authoritative and the owner of the slot can always
    /// rebuild it from the store. A slot name used with two different types
    /// is a programming error and panics.
    pub fn derived_slot<T: Default + std::any::Any + Send + Sync>(
        &self,
        name: &'static str,
    ) -> Arc<T> {
        let mut slots = self.derived.lock();
        let slot = slots
            .entry(name)
            .or_insert_with(|| Arc::new(T::default()) as Arc<dyn std::any::Any + Send + Sync>);
        Arc::clone(slot)
            .downcast::<T>()
            .unwrap_or_else(|_| panic!("derived slot {name} holds another type"))
    }

    /// The process-owned serving principal stamped into the native mutation
    /// envelope. Caller attribution travels separately in the action receipt.
    pub fn owner_principal(&self) -> &str {
        &self.serving_principal
    }

    pub(super) fn scope_handle(
        &self,
        tenant_id: &str,
    ) -> Result<Arc<OwnedStoreHandle<medulla_storage::AgentLibraryOwner>>, String> {
        medulla_agent_types::agent_library::validate_key(tenant_id, "agent-library")?;
        if let Some(handle) = self.scopes.lock().get(tenant_id) {
            return Ok(Arc::clone(handle));
        }
        let identity = medulla_mutation_types::mutation_scope::MutationScopeIdentity::fixed_native(
            tenant_id,
            DurabilityDomain::ControlPlane,
            AGENT_LIBRARY_SCOPE_RESOURCE,
            AGENT_LIBRARY_SCOPE_INCARNATION,
        )?;
        let handle = bind_scope(&self.kernel, &identity)?;
        // The physical owner is shared by tenants, but each tenant has its own
        // native mutation ledger/version/fence namespace.  A freshly bound
        // tenant must therefore receive the same ledger census bootstrap as
        // the process bootstrap scope before the first write can resolve
        // replay or read its authoritative version.
        self.mutations.bootstrap_ledger(&handle)?;
        self.scopes
            .lock()
            .insert(tenant_id.to_string(), Arc::clone(&handle));
        Ok(handle)
    }

    pub fn read(&self) -> Result<ScopedRead<'_, medulla_storage::AgentLibraryOwner>, String> {
        self.kernel.read_scope(&self.bootstrap)
    }

    /// Open one admitted write on a tenant's `owner` scope through this store's mutation
    /// kernel. The decision and catalog ledgers of the crate above write through it; the
    /// kernel itself stays private to this store.
    pub fn open_owner_write<'a>(
        &'a self,
        owner: &OwnedStoreHandle<medulla_storage::AgentLibraryOwner>,
    ) -> Result<AdmittedMutation<'a, medulla_storage::AgentLibraryOwner>, String> {
        self.mutations.open_write(owner)
    }

    /// Read the current head for one tenant/agent pair.
    pub fn current(
        &self,
        tenant_id: &str,
        agent_id: &str,
    ) -> Result<Option<AgentLibraryEntry>, String> {
        medulla_agent_types::agent_library::validate_key(tenant_id, agent_id)?;
        let read = self.read()?;
        let (_, entries) = read_history(&read, tenant_id, agent_id)?;
        Ok(entries.into_iter().last())
    }

    /// Read the retained append-only revision stream for one tenant/agent pair.
    /// The stream includes a final retired tombstone when the entry is retired.
    pub fn revisions(
        &self,
        tenant_id: &str,
        agent_id: &str,
    ) -> Result<Vec<AgentLibraryEntry>, String> {
        medulla_agent_types::agent_library::validate_key(tenant_id, agent_id)?;
        let read = self.read()?;
        let (_, entries) = read_history(&read, tenant_id, agent_id)?;
        Ok(entries)
    }

    // There is deliberately NO `entry_ref(tenant, agent, revision)` here.
    //
    // It existed, was `pub`, had no caller, and was named exactly what an
    // integrator reaches for when it wants a delegation target -- while
    // filtering on the PINNED revision's lifecycle. A tombstone is a separate,
    // later revision, so the pinned row stays `Published` forever and that
    // filter can never see a retirement: the function would happily hand back a
    // reference to a withdrawn agent. The graph and template resolvers document
    // and avoid exactly this trap (`resolve_composed_graph`,
    // `instantiate_template`), and so does `retained_agent` on the delegation
    // path, which reads the HEAD's lifecycle first.
    //
    // Anything that needs a delegable reference must go through a resolver that
    // checks the head. `revisions()` above still serves the historical read.

    /// Read the terminal mutation receipt for one caller operation, if it has
    /// committed. This is the typed status route's durable source of truth.
    pub fn status(
        &self,
        request: AgentLibraryStatusRequest,
    ) -> Result<Option<AgentLibraryWriteResult>, String> {
        validate_context(self, &request.context)?;
        medulla_agent_types::agent_library::validate_key(
            &request.context.tenant_id,
            &request.agent_id,
        )?;
        let owner = self.scope_handle(&request.context.tenant_id)?;
        let batch_id = batch_id(&request.context.idempotency_key)?;
        let Some(evidence) = read_status_evidence(self, &owner, &request.context, &batch_id)?
        else {
            return Ok(None);
        };
        if receipt_result(&evidence.receipt)? != record_result(&evidence.record)? {
            return Err(
                "CORRUPT_MUTATION_LEDGER: Agent Library status result differs from its receipt"
                    .to_string(),
            );
        }
        let expected_event_bytes = evidence
            .record
            .batch
            .outbox
            .first()
            .map(|intent| intent.payload.as_slice())
            .ok_or_else(|| "Agent Library receipt has no outbox event".to_string())?;
        let result = replay_record(
            &evidence.record,
            &request.context,
            request.kind,
            &request.agent_id,
            None,
            expected_event_bytes,
        )?;
        Ok(Some(result))
    }
}

struct AgentLibraryStatusEvidence {
    record: medulla_protocol_types::mutation_batch::MutationBatchRecord,
    receipt: MutationReceipt,
}

fn read_status_evidence(
    store: &AgentLibraryStore,
    owner: &Arc<OwnedStoreHandle<medulla_storage::AgentLibraryOwner>>,
    context: &AgentLibraryMutationContext,
    batch_id: &str,
) -> Result<Option<AgentLibraryStatusEvidence>, String> {
    let read = store.kernel.read_scope(owner)?;
    let record = medulla_transaction::read_ledger(&read, batch_id)?;
    let replay_row = medulla_transaction::read_replay_operation(&read, &context.idempotency_key)?;
    let (record, replay_row) =
        match (record, replay_row) {
            (None, None) => return Ok(None),
            (None, Some(_)) => return Err(
                "CORRUPT_MUTATION_LEDGER: Agent Library status has a dangling typed replay receipt"
                    .to_string(),
            ),
            (Some(_), None) => {
                return Err(
                    "CORRUPT_MUTATION_LEDGER: Agent Library status has no typed replay receipt"
                        .to_string(),
                );
            }
            (Some(record), Some(replay_row)) => (record, replay_row),
        };
    let receipt = match &replay_row.recorded {
        RecordedOperation::Receipt(receipt) => receipt.as_ref(),
        RecordedOperation::Batch(_) => {
            return Err(
                "CORRUPT_MUTATION_LEDGER: Agent Library status has no typed replay receipt"
                    .to_string(),
            );
        }
    };
    receipt.validate()?;
    validate_status_identity(
        owner.as_ref(),
        context,
        batch_id,
        &record,
        &replay_row,
        receipt,
    )?;
    Ok(Some(AgentLibraryStatusEvidence {
        record,
        receipt: receipt.clone(),
    }))
}

fn validate_status_identity(
    owner: &OwnedStoreHandle<medulla_storage::AgentLibraryOwner>,
    context: &AgentLibraryMutationContext,
    batch_id: &str,
    record: &medulla_protocol_types::mutation_batch::MutationBatchRecord,
    replay_row: &medulla_storage_layout::tables::OperationReplayRow,
    receipt: &MutationReceipt,
) -> Result<(), String> {
    let expected_scope =
        medulla_protocol_types::mutation_batch::authority_scope_for(owner.identity())?;
    if replay_row.identity != *owner.identity()
        || replay_row.idempotency_key != context.idempotency_key
        || replay_row.batch_id != batch_id
        || record.identity != *owner.identity()
        || record.batch.batch_id != batch_id
        || receipt.disposition.as_str() != "committed"
        || receipt.scope != expected_scope
        || receipt.operation_replay_digest != replay_row.operation_replay_digest
    {
        return Err(
            "CORRUPT_MUTATION_LEDGER: Agent Library status receipt identity is invalid".to_string(),
        );
    }
    Ok(())
}

fn bind_scope(
    kernel: &StorageKernel,
    identity: &medulla_mutation_types::mutation_scope::MutationScopeIdentity,
) -> Result<Arc<OwnedStoreHandle<medulla_storage::AgentLibraryOwner>>, String> {
    let authority = medulla_kernel::store_authority::process_authority();
    let grant = kernel.authenticate_scope::<medulla_storage::AgentLibraryOwner>(
        authority.as_ref(),
        identity.clone(),
        authority.principal().to_string(),
        &authority.proof(),
    )?;
    kernel.bind_serving_scope(grant, 0).map(Arc::new)
}

/// Ask the canonical replay kernel about this attempt nonce before reading any
/// retained definition or current version. This is a nonce-only lookup in the
/// same admitted write; the stable operation identity is resolved immediately
/// afterwards, still before any owner rows or current version are read.
pub(super) fn resolve_nonce_first(
    mutations: &MutationKernel,
    txn: &medulla_transaction::AdmittedMutation<'_, medulla_storage::AgentLibraryOwner>,
    context: &AgentLibraryMutationContext,
) -> Result<medulla_identity_relations::authority::NonceReplayKey, String> {
    let nonce = medulla_identity_relations::authority::NonceReplayKey {
        protocol_id: medulla_method_contract::contract::ProtocolId::new(
            medulla_identity_relations::authority::AUTHORITY_PROTOCOL_V1,
        )?,
        catalog_digest: medulla_method_contract::contract::Digest256::parse(
            medulla_capabilities::contract_catalog_digest(),
        )?,
        audience: medulla_method_contract::contract::AudienceId::new(
            medulla_protocol_types::mutation_batch::ENGINE_AUDIENCE,
        )?,
        actor: medulla_method_contract::contract::ActorId::new(context.caller_principal.clone())?,
        tenant: medulla_method_contract::contract::TenantId::new(context.tenant_id.clone())?,
        nonce: context.attempt_nonce,
    };
    if let Some(idempotency_key) = mutations.resolve_nonce(txn, &nonce)? {
        return Err(format!(
            "REPLAY_NONCE_CONSUMED: attempt nonce already consumed by '{idempotency_key}'"
        ));
    }
    Ok(nonce)
}

/// Stamp the owner's current policy digest and the operation's purpose.
///
/// `purpose_id` rather than a record-typed enum, for the same reason as
/// [`agent_library_operation_identity`]: both record families in this owner
/// need it, and the purpose is the only thing that differs.
pub(super) fn admitted_context(
    context: &AgentLibraryMutationContext,
    purpose_id: &str,
) -> Result<AgentLibraryMutationContext, String> {
    let mut admitted = context.clone();
    admitted.policy_digest = current_agent_library_policy_digest()?;
    admitted.purpose_id = purpose_id.to_string();
    Ok(admitted)
}

/// Build the stable logical operation identity before the domain opens any
/// retained revision row. The full batch later carries its physical outbox
/// bytes; this identity includes only retry-stable Agent Library intent.
/// The replay identity of one owner mutation.
///
/// `kind_name` rather than a record-typed enum: this owner carries two record
/// families (RF-ADR-008), and every part of the identity below is already
/// expressed in primitives. The name is folded into the canonical payload
/// digest, so an entry operation and a graph operation on the same id and
/// revision can never resolve to the same replay identity.
pub(super) fn agent_library_operation_identity(
    owner: &OwnedStoreHandle<medulla_storage::AgentLibraryOwner>,
    context: &AgentLibraryMutationContext,
    kind_name: &str,
    agent_id: &str,
    expected_revision: u64,
    definition_digest: Option<&str>,
) -> Result<medulla_identity_relations::authority::OperationReplayIdentity, String> {
    use medulla_identity_relations::authority::AUTHORITY_PROTOCOL_V1;
    use medulla_method_contract::contract::{
        ActorId, AudienceId, Digest256, IdempotencyKey, MethodId, Operation, PolicyRevision,
        ProtocolId, PurposeKind, ResourceId, SchemaId, TenantId,
    };

    let scope = medulla_protocol_types::mutation_batch::authority_scope_for(owner.identity())?;
    let catalog_digest = Digest256::parse(medulla_capabilities::contract_catalog_digest())?;
    let method = MethodId::new("ApplyMutation")?;
    let (method_schema_id, method_schema_digest) =
        medulla_capabilities::method_schema("ApplyMutation")
            .map(|(schema, digest)| (SchemaId::new(schema), Digest256::from_bytes(digest)))
            .ok_or_else(|| "ApplyMutation is missing from the contract catalog".to_string())?;
    let method_schema_id = method_schema_id?;
    let definition_digest = definition_digest.unwrap_or("");
    let canonical_payload_digest = Digest256::framed(
        b"eg/agent-library-operation/v1",
        &[
            kind_name.as_bytes(),
            context.tenant_id.as_bytes(),
            agent_id.as_bytes(),
            &expected_revision.to_be_bytes(),
            definition_digest.as_bytes(),
            context.actor_scope.as_bytes(),
            context.purpose_id.as_bytes(),
            context.policy_revision.as_bytes(),
            context.policy_digest.as_bytes(),
            context.policy_decision_id.as_bytes(),
        ],
    )?;
    let operation = medulla_identity_relations::authority::OperationReplayIdentity {
        schema_version: ResourceId::new("operation-replay-identity.v1")?,
        protocol_id: ProtocolId::new(AUTHORITY_PROTOCOL_V1)?,
        catalog_digest,
        tenant: TenantId::new(context.tenant_id.clone())?,
        actor: ActorId::new(context.caller_principal.clone())?,
        audience: AudienceId::new(medulla_protocol_types::mutation_batch::ENGINE_AUDIENCE)?,
        authority_scope: scope.clone(),
        operation: Operation::new("mutation")?,
        purpose_kind: PurposeKind::new("graph_write")?,
        purpose_resource: Some(scope.scope_id.clone()),
        method,
        method_schema_id,
        method_schema_digest,
        canonical_payload_digest,
        policy_revision: PolicyRevision::new(context.policy_revision.clone())?,
        policy_epoch: medulla_protocol_types::mutation_batch::POLICY_EPOCH,
        policy_digest: parse_prefixed_digest(&context.policy_digest)?,
        idempotency_key: IdempotencyKey::new(context.idempotency_key.clone())?,
    };
    operation.validate()?;
    Ok(operation)
}

pub fn validate_context(
    store: &AgentLibraryStore,
    context: &AgentLibraryMutationContext,
) -> Result<(), String> {
    context.validate()?;
    if context.principal != store.owner_principal() {
        return Err(
            "agent library context principal must be the authenticated EG process principal"
                .to_string(),
        );
    }
    Ok(())
}

fn validate_context_matches_draft(
    context: &AgentLibraryMutationContext,
    draft: &AgentLibraryEntryDraft,
) -> Result<(), String> {
    if context.tenant_id != draft.tenant_id {
        return Err("agent library context tenant does not match its definition".to_string());
    }
    Ok(())
}

pub(super) fn require_expected_revision(expected: u64, current: u64) -> Result<(), String> {
    if expected == current {
        Ok(())
    } else {
        Err(format!(
            "STALE_AGENT_LIBRARY_REVISION: expected {expected} but current is {current}"
        ))
    }
}

pub fn next_revision(expected: u64) -> Result<u64, String> {
    let next = expected
        .checked_add(1)
        .ok_or_else(|| "agent library revision overflow".to_string())?;
    if next > MAX_AGENT_LIBRARY_REVISIONS as u64 {
        return Err(format!(
            "agent library revision limit exceeded: maximum is {MAX_AGENT_LIBRARY_REVISIONS}"
        ));
    }
    Ok(next)
}

fn agent_library_operations(
    kind: AgentLibraryMutationKind,
    entry: &AgentLibraryEntry,
) -> Vec<MutationOperation> {
    super::agent_revision::lifecycle_operations(
        format!("agent_library_{}", write::library_verb(kind).as_str()),
        entry.definition_digest.clone(),
    )
}

pub(super) fn effective_agent_library_policy_digest(
    operations: &[MutationOperation],
) -> Result<medulla_method_contract::contract::Digest256, String> {
    medulla_server_batch_compile::batch_compile::compile::effective_policy_digest(
        &medulla_method_contract::contract::MethodId::new("ApplyMutation")?,
        operations,
    )
}

pub fn current_agent_library_policy_digest() -> Result<String, String> {
    let operations = super::agent_revision::lifecycle_operations(
        "agent_library_policy".to_string(),
        String::new(),
    );
    Ok(format!(
        "sha256:{}",
        effective_agent_library_policy_digest(&operations)?.to_hex()
    ))
}

pub(super) fn parse_prefixed_digest(
    value: &str,
) -> Result<medulla_method_contract::contract::Digest256, String> {
    value
        .strip_prefix("sha256:")
        .ok_or_else(|| "agent library policy digest is not canonical".to_string())
        .and_then(medulla_method_contract::contract::Digest256::parse)
}

fn apply_entry_rows(
    owner_write: &AdmittedOwnerWrite<'_, medulla_storage::AgentLibraryOwner>,
    context: &AgentLibraryMutationContext,
    expected_revision: u64,
    entry: &AgentLibraryEntry,
    entry_bytes: &[u8],
) -> Result<(), String> {
    let mut heads = owner_write.open_table(medulla_storage::AGENT_LIBRARY_HEADS)?;
    let actual_revision = heads
        .get((context.tenant_id.as_str(), entry.agent_id.as_str()))
        .map_err(|error| error.to_string())?
        .map(|value| value.value())
        .unwrap_or(0);
    require_expected_revision(expected_revision, actual_revision)?;
    if entry.entry_revision != next_revision(expected_revision)? {
        return Err("agent library entry revision does not follow its expected head".to_string());
    }
    let mut revisions = owner_write.open_table(medulla_storage::AGENT_LIBRARY_REVISIONS)?;
    if actual_revision > 0 {
        let current = revisions
            .get((
                context.tenant_id.as_str(),
                entry.agent_id.as_str(),
                actual_revision,
            ))
            .map_err(|error| error.to_string())?
            .ok_or_else(|| "agent library head points to a missing revision".to_string())?;
        let current = decode_entry(current.value())?;
        if current.is_retired() {
            return Err("retired agent library entries cannot be resurrected".to_string());
        }
    }
    if revisions
        .get((
            context.tenant_id.as_str(),
            entry.agent_id.as_str(),
            entry.entry_revision,
        ))
        .map_err(|error| error.to_string())?
        .is_some()
    {
        // Unreachable through the wire: the head compare-and-set refuses first with
        // `STALE_AGENT_LIBRARY_REVISION`. Kept as a storage invariant (MEDULLA-ORCH-VOCAB-R800.3):
        // a stored revision is never rewritten.
        return Err(format!(
            "agent library revision {} of {} is already stored",
            entry.entry_revision, entry.agent_id
        ));
    }
    revisions
        .insert(
            (
                context.tenant_id.as_str(),
                entry.agent_id.as_str(),
                entry.entry_revision,
            ),
            entry_bytes,
        )
        .map_err(|error| error.to_string())?;
    heads
        .insert(
            (context.tenant_id.as_str(), entry.agent_id.as_str()),
            entry.entry_revision,
        )
        .map_err(|error| error.to_string())?;
    Ok(())
}

/// Encode the stable Agent Library result through the shared DomainResult
/// contract. The legacy batch record still carries opaque bytes, but those
/// bytes now have one schema-tagged representation instead of reusing the
/// outbox event as a second result authority. A newer finish seam can persist
/// this exact `MutationResult` directly in the typed receipt.
fn encode_domain_result(result: &AgentLibraryCommittedResult) -> Result<Vec<u8>, String> {
    let mutation_result = domain_result_for(result)?;
    medulla_storage_layout::codec::encode_bounded(&mutation_result, "agent library domain result")
}

fn domain_result_for(result: &AgentLibraryCommittedResult) -> Result<MutationResult, String> {
    result.validate()?;
    let payload = medulla_storage_layout::codec::encode_bounded(
        result,
        "agent library domain result payload",
    )?;
    let payload = medulla_method_contract::contract::RecordBytes::new(payload)?;
    Ok(MutationResult::DomainResult {
        schema_id: medulla_method_contract::contract::SchemaId::new(
            AGENT_LIBRARY_RESULT_SCHEMA_ID,
        )?,
        payload_digest: payload.digest()?,
        payload,
    })
}

/// `pub(super)` for [`super::agent_pin_resolution`], which resolves a pin
/// against this layer and therefore has to read this layer's rows.
pub(super) fn decode_entry(bytes: &[u8]) -> Result<AgentLibraryEntry, String> {
    let entry: AgentLibraryEntry =
        medulla_connector_pack_records::agent_row::decode(bytes, "Agent Library row")?;
    entry.validate()?;
    Ok(entry)
}

fn validate_entry_key(
    entry: &AgentLibraryEntry,
    tenant_id: &str,
    agent_id: &str,
    revision: u64,
) -> Result<(), String> {
    if entry.tenant_id != tenant_id
        || entry.agent_id != agent_id
        || entry.entry_revision != revision
    {
        return Err("Agent Library row key does not match its typed entry".to_string());
    }
    Ok(())
}

pub fn batch_id(idempotency_key: &str) -> Result<String, String> {
    if idempotency_key.is_empty()
        || idempotency_key.trim() != idempotency_key
        || idempotency_key.chars().any(char::is_control)
    {
        return Err("agent library idempotency key is invalid".to_string());
    }
    Ok(format!("agent-library/v1/{idempotency_key}"))
}

impl BundledStoreSource for AgentLibraryStore {
    fn file_name(&self) -> &'static str {
        AGENT_LIBRARY_FILE
    }

    fn copy_into(&self, destination: &Path) -> Result<u64, String> {
        let (revisions, heads) = {
            let read = self.read()?;
            let revisions = read
                .open_owner_table(medulla_storage::AGENT_LIBRARY_REVISIONS)?
                .len()
                .map_err(|error| error.to_string())?;
            let heads = read
                .open_owner_table(medulla_storage::AGENT_LIBRARY_HEADS)?
                .len()
                .map_err(|error| error.to_string())?;
            (revisions, heads)
        };
        let counts = medulla_storage::backup_recovery_store(&self.kernel, destination)?;
        Ok(revisions
            .saturating_add(heads)
            .saturating_add(counts.batches))
    }

    fn is_durable(&self) -> bool {
        true
    }
}

/// Typed access to the type-erased Agent Library handle held by `ServerState`
/// (MEDULLA-CONTRACT-R056.8).
pub trait AgentLibraryStateExt {
    /// The retained Agent Library handle, when one has been opened.
    fn agent_library(&self) -> Option<Arc<AgentLibraryStore>>;
    /// Retain (or clear) the Agent Library handle.
    fn set_agent_library(&mut self, store: Option<Arc<AgentLibraryStore>>);
    /// Open (once) and return the shared Agent Library handle under the
    /// configured persist directory.
    fn ensure_agent_library(&mut self) -> Result<Arc<AgentLibraryStore>, String>;
}

impl AgentLibraryStateExt for medulla_server_api::state::ServerState {
    fn agent_library(&self) -> Option<Arc<AgentLibraryStore>> {
        self.agent_library
            .as_ref()
            .and_then(|h| Arc::clone(h).downcast::<AgentLibraryStore>().ok())
    }

    fn set_agent_library(&mut self, store: Option<Arc<AgentLibraryStore>>) {
        self.agent_library = store.map(|s| s as medulla_server_api::state::ErasedHandle);
    }

    fn ensure_agent_library(&mut self) -> Result<Arc<AgentLibraryStore>, String> {
        if let Some(store) = self.agent_library() {
            return Ok(store);
        }
        let persist_dir = self
            .persist_dir
            .as_deref()
            .ok_or_else(|| "Agent Library requires a configured persist directory".to_string())?;
        let store = open_shared_agent_library(&self.agent_library_open, persist_dir)?;
        self.set_agent_library(Some(Arc::clone(&store)));
        Ok(store)
    }
}

/// [`AgentLibraryStore::check_step_agents`] on the shared store. Steps without an agent open no
/// store.
pub async fn check_step_agents(
    state: &Arc<tokio::sync::RwLock<medulla_server_api::state::ServerState>>,
    tenant_id: &str,
    agents: impl IntoIterator<Item = medulla_method_contract::plan_step::StepAgent>,
) -> Result<(), String> {
    let agents: std::collections::BTreeSet<_> = agents.into_iter().collect();
    if agents.is_empty() {
        return Ok(());
    }
    shared_agent_library(state)
        .await?
        .check_step_agents(tenant_id, &agents)
}

/// The Agent Library handle for an async request or worker path, WITHOUT queueing
/// on the process-wide `ServerState` write lock when the handle is already open.
///
/// A read guard adopts an open handle. The first open (a recovery scan on a
/// store without its clean marker) runs on the blocking pool outside every state
/// guard, serialized by the shared open slot, and only the publish takes a short
/// write. Every ConnectorPack call used to take `state.write()` just to clone
/// this `Arc`, so a status read queued behind any long state holder and the
/// first call after boot opened the store under that lock on a runtime worker
/// (BUG-009).
pub async fn shared_agent_library(
    state: &Arc<tokio::sync::RwLock<medulla_server_api::state::ServerState>>,
) -> Result<Arc<AgentLibraryStore>, String> {
    let (persist_dir, slot) = {
        let guard = state.read().await;
        if let Some(store) = guard.agent_library() {
            return Ok(store);
        }
        let persist_dir = guard
            .persist_dir
            .clone()
            .ok_or_else(|| "Agent Library requires a configured persist directory".to_string())?;
        (persist_dir, Arc::clone(&guard.agent_library_open))
    };
    let opened =
        tokio::task::spawn_blocking(move || open_shared_agent_library(&slot, &persist_dir))
            .await
            .map_err(|error| format!("agent library open task failed: {error}"))??;
    let mut guard = state.write().await;
    if let Some(existing) = guard.agent_library() {
        return Ok(existing);
    }
    guard.set_agent_library(Some(Arc::clone(&opened)));
    Ok(opened)
}

/// Release the process's Agent Library handles at graceful shutdown so the
/// store closes and writes its clean-shutdown marker; the next boot then skips
/// the O(rows) recovery scan (BUG-009). Returns whether this was the last
/// handle; a handle still held elsewhere closes when that holder drops it.
pub async fn close_agent_library(
    state: &Arc<tokio::sync::RwLock<medulla_server_api::state::ServerState>>,
) -> bool {
    let (published, slot) = {
        let mut guard = state.write().await;
        let published = guard.agent_library.take();
        let slot = guard.agent_library_open.lock().take();
        (published, slot)
    };
    let handle = slot.or(published);
    let Some(handle) = handle else {
        return true;
    };
    // The published handle and the slot are the same allocation; both are taken.
    let last = Arc::strong_count(&handle) == 1;
    tokio::task::spawn_blocking(move || drop(handle))
        .await
        .map(|()| last)
        .unwrap_or(false)
}

/// Open one physical Agent Library handle across request and background paths.
pub fn open_shared_agent_library(
    slot: &Mutex<Option<medulla_server_api::state::ErasedHandle>>,
    persist_dir: &str,
) -> Result<Arc<AgentLibraryStore>, String> {
    let mut guard = slot.lock();
    if let Some(store) = guard
        .as_ref()
        .and_then(|h| Arc::clone(h).downcast::<AgentLibraryStore>().ok())
    {
        return Ok(store);
    }
    let store = Arc::new(AgentLibraryStore::open(persist_dir)?);
    *guard = Some(Arc::clone(&store) as medulla_server_api::state::ErasedHandle);
    Ok(store)
}

#[cfg(test)]
mod shared_open_tests {
    /// BUG-009: graceful shutdown releases the Agent Library handles, so the
    /// store closes with its clean-shutdown marker and the next boot skips the
    /// O(rows) recovery scan; the async path opens it off the runtime.
    #[test]
    fn shutdown_close_leaves_the_clean_marker() {
        let directory = tempfile::tempdir().unwrap();
        let mut state = medulla_server_api::state::ServerState::new_for_test(
            "bug009-secret",
            medulla_server_api::state::ServerState::test_isolation("bug009-agent"),
        );
        state.persist_dir = Some(directory.path().to_str().unwrap().to_owned());
        let state = std::sync::Arc::new(tokio::sync::RwLock::new(state));
        let runtime = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap();
        let last = runtime.block_on(async {
            let first = super::shared_agent_library(&state).await.unwrap();
            let again = super::shared_agent_library(&state).await.unwrap();
            assert!(std::sync::Arc::ptr_eq(&first, &again), "one shared handle");
            drop((first, again));
            super::close_agent_library(&state).await
        });
        assert!(last, "shutdown held the last Agent Library handle");
        let marker = directory
            .path()
            .join(format!("{}.clean", super::AGENT_LIBRARY_FILE));
        assert!(
            marker.exists(),
            "a cleanly closed store carries its clean marker"
        );
        runtime.block_on(async {
            assert!(state.read().await.agent_library.is_none());
            assert!(state.read().await.agent_library_open.lock().is_none());
        });
    }

    #[test]
    fn concurrent_agent_library_opens_share_one_handle() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().to_str().unwrap().to_owned();
        let slot = std::sync::Arc::new(parking_lot::Mutex::new(None));
        let barrier = std::sync::Arc::new(std::sync::Barrier::new(8));
        let threads: Vec<_> = (0..8)
            .map(|_| {
                let (slot, barrier, path) = (slot.clone(), barrier.clone(), path.clone());
                std::thread::spawn(move || {
                    medulla_kernel::test_rendezvous::meet(&barrier, "agent library open");
                    super::open_shared_agent_library(&slot, &path).unwrap()
                })
            })
            .collect();
        let handles: Vec<_> = threads
            .into_iter()
            .map(|thread| {
                medulla_kernel::test_rendezvous::join_bounded(thread, "agent library open")
            })
            .collect();
        assert!(handles
            .iter()
            .all(|handle| std::sync::Arc::ptr_eq(&handles[0], handle)));
    }

    #[test]
    fn failed_agent_library_open_does_not_poison_slot() {
        let directory = tempfile::tempdir().unwrap();
        let file = directory.path().join("not-a-directory");
        std::fs::write(&file, b"fixture").unwrap();
        let slot = parking_lot::Mutex::new(None);
        assert!(super::open_shared_agent_library(&slot, file.to_str().unwrap()).is_err());
        assert!(
            super::open_shared_agent_library(&slot, directory.path().to_str().unwrap()).is_ok()
        );
    }
}

/// Publish one L2 agent and return the `definition_digest` that resolves it.
///
/// Shared by the graph and template test modules: publishing a graph now
/// RESOLVES every `Agent` node's pin, so a fixture can no longer invent a
/// digest -- it has to be the entry's real one. One definition, so the modules
/// cannot drift.
///
/// Idempotent per store, and deterministic: an entry's definition digest is a
/// hash over its content alone -- no revision, no timestamp -- so seeding the
/// same agent into several stores yields byte-identical pins. The components it
/// is assembled from are seeded first, because L2 -> L1 resolution requires
/// them to exist.
#[cfg(any(test, feature = "test-support"))]
pub fn seed_agent_for_test(
    store: &AgentLibraryStore,
    tenant_id: &str,
    agent_id: &str,
    nonce_index: u8,
) -> String {
    if let Some(existing) = store
        .current(tenant_id, agent_id)
        .expect("read a seeded agent")
    {
        return existing.definition_digest;
    }
    let mut entry = seed_agent_draft_for_test(tenant_id, agent_id, nonce_index);
    super::agent_component::seed_draft_components_for_test(store, &mut entry, nonce_index);
    // A seeding nonce can never collide with a test's own: every test module
    // builds its nonces as `[n; 32]` for a small `n`.
    let mut nonce_bytes = [0xEEu8; 32];
    nonce_bytes[0] = 0xC0u8.wrapping_add(nonce_index);
    let policy_digest = current_agent_library_policy_digest().unwrap();
    store
        .publish(AgentLibraryPublishRequest {
            context: AgentLibraryMutationContext {
                request_id: 90_000 + u64::from(nonce_index),
                principal: store.owner_principal().to_string(),
                caller_principal: format!("principal:sha256:{}", "a".repeat(64)),
                attempt_nonce: medulla_method_contract::contract::Nonce::from_bytes(nonce_bytes),
                tenant_id: tenant_id.to_string(),
                actor_scope: "action-scope:agent-seed".to_string(),
                purpose_id: "agent-library:publish".to_string(),
                policy_revision: "policy-v1".to_string(),
                policy_digest,
                policy_decision_id: "agent-library:decision:policy-v1".to_string(),
                idempotency_key: format!("agent-seed:{tenant_id}:{agent_id}"),
                expected_revision: Some(0),
                trace_id: None,
                created_at_ms: 5,
            },
            entry,
        })
        .expect("the fixture's agent publishes")
        .entry
        .definition_digest
}

/// The agent draft [`seed_agent_for_test`] publishes, with its component pins
/// still carrying placeholder digests for `seed_draft_components_for_test` to
/// rewrite.
#[cfg(any(test, feature = "test-support"))]
pub fn seed_agent_draft_for_test(
    tenant_id: &str,
    agent_id: &str,
    nonce_index: u8,
) -> AgentLibraryEntryDraft {
    use medulla_agent_types::{
        agent_component::AgentComponentKind, agent_component::ComponentDependency,
    };
    let placeholder = format!("sha256:{}", "0".repeat(64));
    let pin = |component_id: &str, kind: AgentComponentKind| ComponentDependency {
        component_id: component_id.to_string(),
        kind,
        definition_digest: placeholder.clone(),
    };
    AgentLibraryEntryDraft {
        agent_id: agent_id.to_string(),
        package_id: "agent-package".to_string(),
        version: "1.0.0".to_string(),
        role: "researcher".to_string(),
        role_digest: format!("sha256:{}", "1".repeat(64)),
        system_prompt: pin("prompt:agent", AgentComponentKind::SystemPrompt),
        tools: vec![pin("tool:search", AgentComponentKind::Tool)],
        skills: vec![pin("skill:reason", AgentComponentKind::Skill)],
        model_profile: pin("model-profile:default", AgentComponentKind::ModelProfile),
        model_identity: "model:default".to_string(),
        ontologies: vec![pin("ontology:agent", AgentComponentKind::Ontology)],
        tenant_id: tenant_id.to_string(),
        actor_scope: "definition:builder-a".to_string(),
        purpose_id: "agent-library:definition".to_string(),
        policy_digest: format!("sha256:{}", "7".repeat(64)),
        // Distinct per agent, so two seeded agents are two different records
        // rather than one definition published under two ids.
        source_revision: format!("agent-seed:{nonce_index}"),
        source_revision_digest: format!("sha256:{}", "8".repeat(64)),
        runtime: Default::default(),
        instantiated_from: None,
    }
}

/// What `medulla-persistence-records-tests` reaches of the store.
#[cfg(any(test, feature = "test-support"))]
impl AgentLibraryStore {
    /// The scope that holds the rows of `tenant_id`.
    pub fn scope_handle_for_test(
        &self,
        tenant_id: &str,
    ) -> Result<Arc<OwnedStoreHandle<medulla_storage::AgentLibraryOwner>>, String> {
        self.scope_handle(tenant_id)
    }

    /// The kernel the store reads through.
    pub fn kernel_for_test(&self) -> &StorageKernel {
        &self.kernel
    }

    /// The kernel the store writes through.
    pub fn mutations_for_test(&self) -> &MutationKernel {
        &self.mutations
    }

    /// The pins that resolve as the store stands now.
    pub fn seen_pins_for_test(
        &self,
        tenant_id: &str,
        subject: &str,
        pins: &[&medulla_agent_types::agent_component::ComponentDependency],
    ) -> Result<crate::agent_component::pins::SeenPins, String> {
        crate::agent_component::pins::SeenPins::of(self, tenant_id, subject, pins)
    }

    /// Resolve `pins` in the write that builds on them.
    pub fn resolve_component_pins_for_test(
        &self,
        write: &medulla_transaction::AdmittedMutation<'_, medulla_storage::AgentLibraryOwner>,
        tenant_id: &str,
        subject: &str,
        pins: &[&medulla_agent_types::agent_component::ComponentDependency],
        seen: &crate::agent_component::pins::SeenPins,
    ) -> Result<(), String> {
        self.resolve_component_pins_in_write(write, tenant_id, subject, pins, seen)
    }
}
