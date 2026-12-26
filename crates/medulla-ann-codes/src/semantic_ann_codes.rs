//! Durable ANN code tier for the semantic index (feature `ann-redb`).
//!
//! RF-RULING-007. One index generation becomes durable as **one admitted
//! `Native(SemanticIndex)` mutation**: the generation's buffers go into the
//! `medulla_ann` owner table of [`medulla_storage::OwnerLayout::SemanticIndex`], keyed
//! `(tenant, binding, generation, part)`, and the binding's live-generation
//! pointer is flipped in the SAME transaction, so a generation never becomes
//! live without its codes and never carries codes it cannot serve from.
//! Retiring a generation is `purge_scope_with`, so its ledger authority and its
//! payload retire together or not at all.
//!
//! **One scope, bound once.** The serving scope is bound at `open` and is this
//! module's ONLY scope: every read is a [`medulla_storage::ScopedRead`] on it and
//! every write is admitted against it through `commit_metadata_fenced`. So
//! probing an unactivated generation creates no authority, and a read after
//! retirement cannot resurrect one, because no read or write path can mint a
//! scope at all.
//!
//! **Deliberate non-goal: a per-generation write scope.** This module once also
//! bound a SEPARATE authenticated `MutationScopeIdentity` per generation
//! (`{binding}:generation:{n}`), cached per generation, so a generation being
//! BUILT held a different ledger scope from the one being SERVED, and retiring
//! it was `purge_scope_with` against that scope plus an
//! `OwnerPayloadRetirement` sweep of its rows. That is not how a generation is
//! isolated or retired here, and reintroducing it would put two authorities on
//! one fact:
//!
//!   * **Isolation** of one generation's payload is a ROW-KEY property, and
//!     [`rows::BoundCodeRows`] holds it: an `medulla_ann` write is bound to exactly
//!     one `(tenant, binding, generation)` and refuses every other key. The
//!     generation number is the only part of that key that comes from request
//!     data, so bounding it is the whole of the property. A second ledger scope
//!     per generation cost two extra committed transactions and bought nothing
//!     the row bound does not already give.
//!   * **Retirement** is the admitted binding lifecycle: `semantic_tombstones`
//!     keyed `(tenant, binding, generation)`, the `SemanticBindingState`
//!     machine, and the active-pointer removal in
//!     `transition_binding_operation` / `drop_binding_operation` — all in ONE
//!     caller-attributed mutation on the serving scope. `activate` and `retire`
//!     are therefore closed (`Refused`) rather than plumbed.
//!
//! `generation_identity` and its per-generation scope binding were removed for
//! that reason and not for want of a caller.
//!
//! Two properties this replaces, both defects rather than plumbing:
//!   * `medulla_ann::redb_store` opened its own `redb::Database` — a leaf crate as a
//!     second physical authority, which RF-RULING-004 forbids.
//!   * it wrote the fixed keys `meta`/`codes`/`refine`, so building generation
//!     `N+1` overwrote the generation `N` that was still serving. The
//!     generation key component is what makes the two coexist.
//!
//! This module holds no physical authority of its own: the shared
//! [`medulla_storage::StorageKernel`] is the sole opener of each file, and every write is admitted, ordered
//! and committed by [`medulla_transaction::MutationKernel`].
//!
//! **Layout.** The one kernel-facing type is `door::ServingDoor`: it holds the
//! serving scope and privately shares one kernel pair per physical owner file,
//! so the chokepoint above is enforced by visibility rather than by
//! convention. The store's lifecycle modules (`binding`, `refresh`, `stage`,
//! `completion`, `activation`, `reconciliation`, `tombstone`) reach durable
//! state only through that door, and the in-write helpers (`persist`,
//! `predecessor`, `checkpoint`) only ever receive a write the door opened.
//!
//! **Tests.** The white-box tests of this module live in the
//! `medulla-ann-codes-tests` crate. They reach the crate-private surface only
//! through `test_access`, which exists only under `cfg(test)` or the
//! `test-support` feature. Without that feature, which no production build
//! enables, `ServingDoor`, its kernels and the in-write helpers keep exactly the
//! visibility described above, so the chokepoint stays enforced by visibility.

use door::ServingDoor;
use medulla_index_types::{semantic_index::SemanticDigest, semantic_index::SemanticIndexError};
use medulla_method_contract::contract::Nonce;
use medulla_storage::ScopeGrantVerifier;
use std::path::Path;
use std::sync::Arc;

mod activation;
mod batch;
mod binding;
mod binding_read;
mod checkpoint;
mod completion;
mod door;
mod persist;
mod predecessor;
mod promotion;
pub mod reconciliation;
mod reconciliation_codec;
mod record;
mod refresh;
mod rows;
mod s6_inputs;
pub mod semantic_source_reconciliation_machine;
mod stage_progress;
pub use s6_inputs::S6Inputs;
pub use stage_progress::StageProgress;
mod serving;
mod stage;
mod tombstone;
mod topics;

#[cfg(any(test, feature = "test-support"))]
pub mod test_access;

/// Errors from the durable ANN code tier.
#[derive(Debug)]
pub enum SemanticCodeError {
    /// Creating the persist dir failed.
    Io(std::io::Error),
    /// A kernel admission, capability, table or commit operation failed.
    Kernel(String),
    /// A stored generation is absent, truncated, or does not describe itself.
    Corrupt(String),
    /// A write was refused by this owner's own checks, for an engine-authored cause from a
    /// closed set (MEDULLA-MEDIA-VOCAB-R001.102.2.1).
    Refused(Refusal),
    /// A source wakeup or its authoritative page was refused for a reason with a declared code.
    SourceRefused(SourceRefusal),
}

/// One refusal by the semantic index owner: its closed, engine-authored cause and the detail
/// text that goes only to the log (MEDULLA-MEDIA-VOCAB-R001.102.2.1). A response names the
/// cause, never the detail, which may carry backend or path text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Refusal {
    cause: RefusalCause,
    detail: String,
}

impl Refusal {
    /// The engine-authored cause a response names.
    pub const fn cause(&self) -> RefusalCause {
        self.cause
    }

    /// The log-only detail. Never part of a response.
    pub fn detail(&self) -> &str {
        &self.detail
    }
}

/// The closed set of causes the semantic index owner refuses for. Each has one stable name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RefusalCause {
    /// One of the owner's own row-key, identity, binding or state checks failed.
    OwnerCheck,
    /// No lease was ever issued for the outbox row a stage names.
    LeaseAbsent,
    /// The stage lease ran out before the stage completed.
    LeaseExpired,
    /// The lease names a generation the binding head has moved past.
    LeaseSuperseded,
    /// A record failed the semantic contract's own validation.
    ContractRejected,
    /// An authoritative source page, row, cursor or proof is inconsistent.
    SourceInconsistent,
    /// A bounded counter or size overflowed.
    BoundExceeded,
    /// A write addressed rows outside the owner's binding or generation.
    ScopeViolation,
    /// A lifecycle transition was refused (a disabled direct path or a missing successor).
    TransitionRefused,
    /// Promotion was blocked by its gate.
    PromotionBlocked,
    /// An engine stage failed.
    StageFailed,
}

impl RefusalCause {
    /// The stable name a response carries.
    pub const fn name(self) -> &'static str {
        match self {
            Self::OwnerCheck => "SEMANTIC_OWNER_CHECK",
            Self::LeaseAbsent => "SEMANTIC_LEASE_ABSENT",
            Self::LeaseExpired => "SEMANTIC_LEASE_EXPIRED",
            Self::LeaseSuperseded => "SEMANTIC_WORKER_GENERATION_SUPERSEDED",
            Self::ContractRejected => "SEMANTIC_CONTRACT_REJECTED",
            Self::SourceInconsistent => "SEMANTIC_SOURCE_INCONSISTENT",
            Self::BoundExceeded => "SEMANTIC_BOUND_EXCEEDED",
            Self::ScopeViolation => "SEMANTIC_SCOPE_VIOLATION",
            Self::TransitionRefused => "SEMANTIC_TRANSITION_REFUSED",
            Self::PromotionBlocked => "PROMOTION_BLOCKED",
            Self::StageFailed => "SEMANTIC_WORKER_STAGE_FAILED",
        }
    }
}

impl SemanticCodeError {
    /// A refusal for `cause`, with `detail` kept for the log only.
    pub fn refusal(cause: RefusalCause, detail: impl Into<String>) -> Self {
        Self::Refused(Refusal {
            cause,
            detail: detail.into(),
        })
    }
}

/// Why a source wakeup or its authoritative page was refused. Each reason has one declared
/// wire code and carries no source or backend text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SourceRefusal {
    /// The owner holds no durable binding for the wakeup.
    BindingAbsent,
    /// The wakeup fails the owner's scope, topic, tenant or payload checks.
    WakeupRejected,
    /// The authoritative read for the wakeup was refused.
    ReadRejected,
    /// The page fails its own validation.
    PageInvalid,
    /// The page revision is not canonical.
    RevisionMalformed,
    /// The page belongs to another source authority than the binding.
    AuthorityMismatch,
    /// The page is older than the binding head.
    RevisionStale,
}

impl SourceRefusal {
    /// The declared server error code of this reason.
    pub const fn code(self) -> &'static str {
        match self {
            Self::BindingAbsent => "SEMANTIC_BINDING_ABSENT",
            Self::WakeupRejected => "SEMANTIC_SOURCE_WAKEUP_REJECTED",
            Self::ReadRejected => "SEMANTIC_SOURCE_READ_REJECTED",
            Self::PageInvalid => "SEMANTIC_SOURCE_PAGE_INVALID",
            Self::RevisionMalformed => "SEMANTIC_SOURCE_REVISION_MALFORMED",
            Self::AuthorityMismatch => "SEMANTIC_SOURCE_AUTHORITY_MISMATCH",
            Self::RevisionStale => "SEMANTIC_SOURCE_REVISION_STALE",
        }
    }
}

impl std::fmt::Display for SemanticCodeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Io(error) => write!(f, "semantic code store io error: {error}"),
            Self::Kernel(error) => write!(f, "semantic code store kernel error: {error}"),
            Self::Corrupt(error) => write!(f, "semantic code store content error: {error}"),
            Self::Refused(refusal) => {
                write!(f, "semantic code store refused: {}", refusal.detail)
            }
            Self::SourceRefused(reason) => {
                write!(f, "semantic source refused: {}", reason.code())
            }
        }
    }
}

impl std::error::Error for SemanticCodeError {}

impl From<std::io::Error> for SemanticCodeError {
    fn from(error: std::io::Error) -> Self {
        Self::Io(error)
    }
}

pub(crate) fn kernel_error(error: impl std::fmt::Display) -> SemanticCodeError {
    SemanticCodeError::Kernel(error.to_string())
}

/// A refusal by this owner's own checks.
pub(crate) fn refused(message: &str) -> SemanticCodeError {
    SemanticCodeError::refusal(RefusalCause::OwnerCheck, message)
}

/// Refuse with `message` unless `condition` holds.
pub(crate) fn ensure(condition: bool, message: &str) -> Result<(), SemanticCodeError> {
    ensure_as(condition, RefusalCause::OwnerCheck, message)
}

/// Refuse for `cause`, with `message` for the log, unless `condition` holds.
pub(crate) fn ensure_as(
    condition: bool,
    cause: RefusalCause,
    message: &str,
) -> Result<(), SemanticCodeError> {
    if condition {
        Ok(())
    } else {
        Err(SemanticCodeError::refusal(cause, message))
    }
}

/// Durable state that does not describe itself.
pub(crate) fn corrupt(message: &str) -> SemanticCodeError {
    SemanticCodeError::Corrupt(message.to_string())
}

/// The stage-intent topics, one per queue class (see [`topics`]).
pub use topics::{
    is_stage_intent_topic, stage_consumer, stage_consumer_parts, stage_intent_topic,
    SEMANTIC_QUEUE_CLASSES,
};

pub use promotion::{PromotionBlocked, PROMOTION_BLOCKED};

/// The outbox topic of a stage receipt, emitted when a stage completes.
pub const SEMANTIC_STAGE_RECEIPT_TOPIC: &str = "engine.semantic-index.stage-receipt.v1";

/// The outbox topic of a binding lifecycle state change.
pub const SEMANTIC_BINDING_STATE_TOPIC: &str = "engine.semantic-index.binding-state.v1";

/// The outbox topic emitted when a binding is dropped.
pub const SEMANTIC_BINDING_DROPPED_TOPIC: &str = "engine.semantic-index.binding-dropped.v1";

/// SQL commits emit a source fact first. EG resolves the matching binding and
/// expands it into the stage-intent topic of the S1 queue class.
pub const SEMANTIC_SOURCE_DIRTY_TOPIC: &str =
    medulla_index_types::semantic_index::SEMANTIC_SOURCE_DIRTY_TOPIC;

/// The outbox topic emitted when a binding is created.
pub const SEMANTIC_BINDING_CREATED_TOPIC: &str = "engine.semantic-index.binding-created.v1";

/// Canonical tenant-owner basename shared by the offline upgrade, server
/// marker check and the migrated serving door.
pub fn tenant_owner_file_name(tenant: &str) -> String {
    door::tenant_store_file_name(tenant)
}

/// Canonical v2 per-binding owner basename used by both serving and the
/// offline tenant-owner upgrade census.
pub fn binding_owner_file_name(tenant: &str, binding: &str) -> String {
    door::store_file_name(tenant, binding)
}

/// Serializable: this is what `Method::SemanticIndex` returns to a
/// connector for every committed semantic mutation.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct SemanticMutationReceipt {
    /// The id of the committed mutation batch.
    pub batch_id: String,
    /// The digest of the committed mutation.
    pub mutation_digest: SemanticDigest,
    /// The store version the mutation was applied to.
    pub source_version: u64,
    /// The store version the mutation produced.
    pub target_version: u64,
    /// Whether this receipt replays an earlier commit of the same idempotency key.
    pub replayed: bool,
}

/// A record the semantic index contract refused, as a store refusal.
pub fn semantic_contract_error(error: SemanticIndexError) -> SemanticCodeError {
    SemanticCodeError::refusal(
        RefusalCause::ContractRejected,
        format!("semantic contract rejected record: {error:?}"),
    )
}

/// Who asked for a caller-attributed (operation-surface) mutation, and under
/// what replay identity.
///
/// RF-RULING-005 requires every `Operation` mutation to carry all three: the
/// verified actor, the idempotency key that makes a retry REPLAY rather than
/// reapply, and the nonce the kernel's replay seal consumes. That is why the
/// triple recurs across eleven medulla-core signatures. Two of the three are bare
/// `&str`, so naming the group is also what stops an actor being passed where
/// an idempotency key belongs.
#[derive(Clone, Copy)]
pub struct OperationAttribution<'a> {
    /// The verified actor that asked for the mutation.
    pub actor: &'a str,
    /// The key that makes a retry replay rather than reapply.
    pub idempotency_key: &'a str,
    /// The nonce the kernel's replay seal consumes.
    pub nonce: Nonce,
}

/// Inputs for reopening one already-migrated tenant owner. Constructing
/// these inputs grants no serving authority: the caller must separately prove
/// the tenant activation before calling `open_tenant`.
pub struct ExistingTenantOwnerOpen<'a> {
    /// The verifier that checks the caller's scope grant.
    pub verifier: Arc<dyn ScopeGrantVerifier>,
    /// The authenticated principal opening the owner.
    pub principal: &'a str,
    /// The principal's proof of the grant.
    pub proof: &'a [u8],
    /// The tenant whose owner is reopened.
    pub tenant: &'a str,
    /// The binding served from the owner.
    pub binding: &'a str,
}

/// Durable, kernel-backed ANN code tier for one `(tenant, binding)` semantic
/// index, holding any number of generations of which exactly one is live.
pub struct SemanticCodeStore {
    /// The store's only access to a kernel: the serving scope bound once at
    /// `open` and the one door every durable write passes through. See the
    /// module's per-generation-scope non-goal.
    door: ServingDoor,
    tenant: String,
    binding: String,
    /// The engine-owned model config the promotion gate reads
    /// (MEDULLA-UNIFIED-DATA-PLANE-R040.3).
    model_config: std::sync::RwLock<
        Option<medulla_catalog_source_types::embedding_promotion::SemanticModelConfig>,
    >,
}

impl std::fmt::Debug for SemanticCodeStore {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SemanticCodeStore")
            .field("tenant", &self.tenant)
            .field("binding", &self.binding)
            .finish_non_exhaustive()
    }
}

impl SemanticCodeStore {
    fn with_door(door: ServingDoor, tenant: &str, binding: &str) -> Self {
        Self {
            door,
            tenant: tenant.to_string(),
            binding: binding.to_string(),
            model_config: std::sync::RwLock::new(None),
        }
    }

    /// Open (or create) this binding's owner file through the storage kernel
    /// under [`medulla_storage::OwnerLayout::SemanticIndex`].
    ///
    /// The file name is derived from `(tenant, binding)`, because one physical
    /// file serves one binding: two bindings opened against the same directory
    /// would otherwise collide on redb's file lock.
    ///
    /// `verifier` is the composition root's proof authority: only it may decide
    /// that `principal` is entitled to serve this binding's scope. It is used
    /// here and not retained: the serving scope is the only scope this store
    /// binds, so there is no later authentication to hold it for.
    pub fn open(
        dir: &Path,
        verifier: Arc<dyn ScopeGrantVerifier>,
        principal: &str,
        proof: &[u8],
        tenant: &str,
        binding: &str,
    ) -> Result<Self, SemanticCodeError> {
        let door = ServingDoor::open(dir, verifier.as_ref(), principal, proof, tenant, binding)?;
        Ok(Self::with_door(door, tenant, binding))
    }

    /// Resolve a binding that already exists in one activated tenant owner.
    /// This never creates a file, scope binding or replay-ledger authority.
    pub fn open_tenant(
        path: &Path,
        input: ExistingTenantOwnerOpen<'_>,
    ) -> Result<Self, SemanticCodeError> {
        let door = ServingDoor::open_tenant(
            path,
            input.verifier.as_ref(),
            input.principal,
            input.proof,
            input.tenant,
            input.binding,
        )?;
        Ok(Self::with_door(door, input.tenant, input.binding))
    }
}
