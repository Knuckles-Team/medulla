//! The test-access seam: the crate-private surface the white-box tests in
//! `medulla-ann-codes-tests` reach, and nothing else.
//!
//! This module exists only under `cfg(test)` or the `test-support` feature.
//! No production build enables that feature, so in every production build
//! this module is absent, `ServingDoor` and its kernels stay private to
//! `door.rs`, and the in-write helpers keep their `pub(super)` visibility: the
//! write door is still enforced by visibility, as the parent module states.
//! The write-door census in `medulla-ann-codes-tests` scans every production
//! file of this module and proves this file is declared only behind that gate.
//!
//! Every item here forwards to the production item of the same name without
//! adding behaviour, so a test that passes through the seam exercises exactly
//! the code a production caller does.

use std::collections::BTreeMap;

use medulla_catalog_source_types::embedding_promotion::{
    ModalityCheckRecord, PromotionModality, PromotionVerdict,
};
use medulla_index_types::semantic_index::{
    SemanticBinding, SemanticBindingStateTransition, SemanticDigest, SemanticGenerationAggregate,
    SemanticGenerationCheckpoint, SemanticGenerationCheckpointUpdate, SemanticGenerationMember,
    SemanticIndexMutation, SemanticStage, SemanticStageArtifact, SemanticStageIntent,
    SemanticStageTransition,
};
use medulla_mutation_types::mutation_scope::{
    MutationOutboxIntent, MutationOutboxLease, MutationScopeIdentity,
};
use medulla_protocol_types::mutation_batch::MutationBatch;
use medulla_storage::{OwnedStoreHandle, ScopedRead, SemanticIndexOwner, StorageKernel};
use medulla_transaction::{
    AdmittedMutation, AdmittedOwnerWrite, MutationKernel, OutboxClaimBudget, OutboxClaimOutcome,
};

use super::door::ServingDoor;
use super::reconciliation::SemanticSourceReconciliationCheckpoint;
use super::{SemanticCodeError, SemanticCodeStore, SemanticMutationReceipt};

pub use super::batch::MetadataMutation;
pub use super::checkpoint::GenerationCoordinates;
pub use super::record::CanonicalRow;

/// The reserved source-progress entity key of the reconciliation continuation.
pub const SEMANTIC_RECONCILIATION_CHECKPOINT_ENTITY: &str =
    super::reconciliation::SEMANTIC_RECONCILIATION_CHECKPOINT_ENTITY;

/// The leading magic of an encoded reconciliation continuation.
pub const SEMANTIC_RECONCILIATION_CHECKPOINT_MAGIC: &[u8] =
    super::reconciliation::SEMANTIC_RECONCILIATION_CHECKPOINT_MAGIC;

/// The largest source cursor a reconciliation continuation may carry.
pub const SEMANTIC_RECONCILIATION_MAX_CURSOR_BYTES: usize =
    super::reconciliation::SEMANTIC_RECONCILIATION_MAX_CURSOR_BYTES;

/// The `part` key of a generation's digest row (`rows::DIGEST_PART`).
pub const DIGEST_PART: &str = super::rows::DIGEST_PART;

/// The serving door of one store, as the white-box tests reach it.
#[derive(Clone, Copy)]
pub struct DoorAccess<'a>(&'a ServingDoor);

impl<'a> DoorAccess<'a> {
    /// The bound serving scope (`ServingDoor::owner`).
    pub fn owner(self) -> &'a OwnedStoreHandle<SemanticIndexOwner> {
        self.0.owner()
    }

    /// One kernel-issued scoped read over the serving scope (`ServingDoor::serving_read`).
    pub fn serving_read(self) -> Result<ScopedRead<'a, SemanticIndexOwner>, SemanticCodeError> {
        self.0.serving_read()
    }

    /// The storage kernel, for seeding rows no production path writes
    /// (`ServingDoor::storage_kernel`).
    pub fn storage_kernel(self) -> &'a StorageKernel {
        self.0.storage_kernel()
    }

    /// The mutation kernel, for seeding rows no production path writes
    /// (`ServingDoor::mutation_kernel`).
    pub fn mutation_kernel(self) -> &'a MutationKernel {
        self.0.mutation_kernel()
    }

    /// Commit owner rows through the door (`ServingDoor::commit_metadata_fenced`).
    pub fn commit_metadata_fenced<B, F>(
        self,
        build: B,
        mutation_digest: SemanticDigest,
        now_ms: u64,
        lease: Option<&MutationOutboxLease>,
        apply: F,
    ) -> Result<SemanticMutationReceipt, SemanticCodeError>
    where
        B: FnOnce(u64) -> Result<MutationBatch, String>,
        F: FnOnce(
            &AdmittedMutation<'_, SemanticIndexOwner>,
            &AdmittedOwnerWrite<'_, SemanticIndexOwner>,
        ) -> Result<(), SemanticCodeError>,
    {
        self.0
            .commit_metadata_fenced(build, mutation_digest, now_ms, lease, apply)
    }

    /// Subscribe one consumer to one outbox topic (`ServingDoor::outbox_subscribe`).
    pub fn outbox_subscribe(self, consumer: &str, topic: &str) -> Result<(), String> {
        self.0.outbox_subscribe(consumer, topic)
    }

    /// Claim pending outbox events for one consumer (`ServingDoor::outbox_claim`).
    pub fn outbox_claim(
        self,
        consumer: &str,
        budget: &mut OutboxClaimBudget,
    ) -> Result<OutboxClaimOutcome, String> {
        self.0.outbox_claim(consumer, budget)
    }
}

/// The store's crate-private methods the white-box tests call, under their
/// production names.
pub trait SemanticCodeStoreTestAccess {
    /// The store's serving door.
    fn door(&self) -> DoorAccess<'_>;

    /// The binding this store serves.
    fn binding_id(&self) -> &str;

    /// Build one maintenance batch (`SemanticCodeStore::metadata_batch`).
    fn metadata_batch(
        &self,
        owner: &OwnedStoreHandle<SemanticIndexOwner>,
        version: u64,
        mutation: MetadataMutation<'_>,
        outbox: Vec<MutationOutboxIntent>,
        created_at_ms: u64,
    ) -> Result<MutationBatch, String>;

    /// Admit one maintenance mutation (`SemanticCodeStore::commit_maintenance`).
    fn commit_maintenance<F>(
        &self,
        mutation: MetadataMutation<'_>,
        outbox: Vec<MutationOutboxIntent>,
        now_ms: u64,
        lease: Option<&MutationOutboxLease>,
        apply: F,
    ) -> Result<SemanticMutationReceipt, SemanticCodeError>
    where
        F: FnOnce(
            &AdmittedMutation<'_, SemanticIndexOwner>,
            &AdmittedOwnerWrite<'_, SemanticIndexOwner>,
        ) -> Result<(), SemanticCodeError>;

    /// The recorded stage mutation of one intent (`SemanticCodeStore::read_stage_mutation`).
    fn read_stage_mutation(
        &self,
        intent_digest: SemanticDigest,
    ) -> Result<Option<SemanticIndexMutation>, SemanticCodeError>;

    /// Write one promotion verdict row (`SemanticCodeStore::write_verdict`).
    fn write_verdict(
        &self,
        rows: &AdmittedOwnerWrite<'_, SemanticIndexOwner>,
        verdict: &PromotionVerdict,
        bytes: &[u8],
    ) -> Result<(), SemanticCodeError>;

    /// Read one stored modality check (`SemanticCodeStore::read_check_in`).
    fn read_check_in(
        &self,
        read: &ScopedRead<'_, SemanticIndexOwner>,
        model_version: u64,
        model_id: &str,
        modality: PromotionModality,
    ) -> Result<Option<ModalityCheckRecord>, SemanticCodeError>;
}

impl SemanticCodeStoreTestAccess for SemanticCodeStore {
    fn door(&self) -> DoorAccess<'_> {
        DoorAccess(&self.door)
    }

    fn binding_id(&self) -> &str {
        &self.binding
    }

    fn metadata_batch(
        &self,
        owner: &OwnedStoreHandle<SemanticIndexOwner>,
        version: u64,
        mutation: MetadataMutation<'_>,
        outbox: Vec<MutationOutboxIntent>,
        created_at_ms: u64,
    ) -> Result<MutationBatch, String> {
        SemanticCodeStore::metadata_batch(self, owner, version, mutation, outbox, created_at_ms)
    }

    fn commit_maintenance<F>(
        &self,
        mutation: MetadataMutation<'_>,
        outbox: Vec<MutationOutboxIntent>,
        now_ms: u64,
        lease: Option<&MutationOutboxLease>,
        apply: F,
    ) -> Result<SemanticMutationReceipt, SemanticCodeError>
    where
        F: FnOnce(
            &AdmittedMutation<'_, SemanticIndexOwner>,
            &AdmittedOwnerWrite<'_, SemanticIndexOwner>,
        ) -> Result<(), SemanticCodeError>,
    {
        SemanticCodeStore::commit_maintenance(self, mutation, outbox, now_ms, lease, apply)
    }

    fn read_stage_mutation(
        &self,
        intent_digest: SemanticDigest,
    ) -> Result<Option<SemanticIndexMutation>, SemanticCodeError> {
        SemanticCodeStore::read_stage_mutation(self, intent_digest)
    }

    fn write_verdict(
        &self,
        rows: &AdmittedOwnerWrite<'_, SemanticIndexOwner>,
        verdict: &PromotionVerdict,
        bytes: &[u8],
    ) -> Result<(), SemanticCodeError> {
        self.write_verdict_for_test(rows, verdict, bytes)
    }

    fn read_check_in(
        &self,
        read: &ScopedRead<'_, SemanticIndexOwner>,
        model_version: u64,
        model_id: &str,
        modality: PromotionModality,
    ) -> Result<Option<ModalityCheckRecord>, SemanticCodeError> {
        self.read_check_in_for_test(read, model_version, model_id, modality)
    }
}

/// `medulla_ann` rows bound to one `(tenant, binding, generation)` (`rows::BoundCodeRows`).
pub struct BoundCodeRows<'t>(super::rows::BoundCodeRows<'t>);

impl<'t> BoundCodeRows<'t> {
    /// Bind `table` to one generation's rows.
    pub fn new(
        table: redb::Table<'t, (&'static str, &'static str, u64, &'static str), &'static [u8]>,
        tenant: &str,
        binding: &str,
        generation: u64,
    ) -> Self {
        Self(super::rows::BoundCodeRows::new(
            table, tenant, binding, generation,
        ))
    }

    /// Insert one row, refusing a key outside the bound generation.
    pub fn insert(
        &mut self,
        key: (&str, &str, u64, &str),
        value: &[u8],
    ) -> Result<(), SemanticCodeError> {
        self.0.insert(key, value)
    }

    /// Write one image part of the bound generation (`BoundCodeRows::put_part`).
    pub fn put_part(&mut self, part: &str, bytes: &[u8]) -> Result<(), SemanticCodeError> {
        self.0.put_part(part, bytes)
    }
}

/// `batch::semantic_digest`.
pub fn semantic_digest(bytes: &[u8]) -> SemanticDigest {
    super::batch::semantic_digest(bytes)
}

/// `record::encode`: a row's canonical CBOR bytes, exactly as the store writes them.
pub fn encode<T: CanonicalRow>(record: &T) -> Result<Vec<u8>, SemanticCodeError> {
    super::record::encode(record)
}

/// `checkpoint::current_checkpoint_from_tables`.
pub fn current_checkpoint_from_tables<TC, TH>(
    checkpoint_table: &TC,
    head_table: &TH,
    at: GenerationCoordinates<'_>,
    stage: SemanticStage,
) -> Result<Option<SemanticGenerationCheckpoint>, SemanticCodeError>
where
    TC: redb::ReadableTable<(&'static str, &'static str, u64, &'static str), &'static [u8]>,
    TH: redb::ReadableTable<
        (&'static str, &'static str, u64, &'static str, &'static str),
        &'static [u8],
    >,
{
    super::checkpoint::current_checkpoint_from_tables(checkpoint_table, head_table, at, stage)
}

/// `checkpoint::authoritative_generation_state`.
pub fn authoritative_generation_state<TP, TS>(
    source_progress_table: &TP,
    stage_table: &TS,
    at: GenerationCoordinates<'_>,
    member_stage: SemanticStage,
    aggregate_stage: SemanticStage,
    current_entity: Option<&str>,
) -> Result<
    (
        SemanticGenerationAggregate,
        BTreeMap<String, SemanticGenerationMember>,
    ),
    SemanticCodeError,
>
where
    TP: redb::ReadableTable<(&'static str, &'static str, u64, &'static str), &'static [u8]>,
    TS: redb::ReadableTable<(&'static str, &'static str, &'static str), &'static [u8]>,
{
    super::checkpoint::authoritative_generation_state(
        source_progress_table,
        stage_table,
        at,
        member_stage,
        aggregate_stage,
        current_entity,
    )
}

/// `persist::persist_generation_checkpoint_update`.
pub fn persist_generation_checkpoint_update(
    rows: &AdmittedOwnerWrite<'_, SemanticIndexOwner>,
    tenant: &str,
    binding: &str,
    transition: &SemanticStageTransition,
    update: &SemanticGenerationCheckpointUpdate,
) -> Result<(), SemanticCodeError> {
    super::persist::persist_generation_checkpoint_update(rows, tenant, binding, transition, update)
}

/// `persist::persist_stage_artifact_with_lease`.
pub fn persist_stage_artifact_with_lease(
    rows: &AdmittedOwnerWrite<'_, SemanticIndexOwner>,
    tenant: &str,
    binding: &str,
    transition: &SemanticStageTransition,
    lease: Option<&MutationOutboxLease>,
    artifact: &SemanticStageArtifact,
) -> Result<(), SemanticCodeError> {
    super::persist::persist_stage_artifact_with_lease(
        rows, tenant, binding, transition, lease, artifact,
    )
}

/// `persist::store_checkpoint`.
pub fn store_checkpoint(
    rows: &AdmittedOwnerWrite<'_, SemanticIndexOwner>,
    tenant: &str,
    binding: &str,
    checkpoint: &SemanticGenerationCheckpoint,
    previous: Option<&SemanticGenerationCheckpoint>,
) -> Result<(), SemanticCodeError> {
    super::persist::store_checkpoint(rows, tenant, binding, checkpoint, previous)
}

/// `persist::advance_checkpoint_head`.
pub fn advance_checkpoint_head(
    rows: &AdmittedOwnerWrite<'_, SemanticIndexOwner>,
    tenant: &str,
    binding: &str,
    successor: &SemanticGenerationCheckpoint,
    previous: Option<&SemanticGenerationCheckpoint>,
) -> Result<(), SemanticCodeError> {
    super::persist::advance_checkpoint_head(rows, tenant, binding, successor, previous)
}

/// `persist::put_bytes_once`.
pub fn put_bytes_once<'k, K>(
    table: &mut redb::Table<'_, K, &[u8]>,
    key: K::SelfType<'k>,
    bytes: &[u8],
) -> Result<(), SemanticCodeError>
where
    K: redb::Key + 'static,
{
    super::persist::put_bytes_once(table, key, bytes)
}

/// `reconciliation::compare_source_revision`.
pub fn compare_source_revision(left: &str, right: &str) -> std::cmp::Ordering {
    super::reconciliation::compare_source_revision(left, right)
}

/// `reconciliation::validate_sql_source_revision`.
pub fn validate_sql_source_revision(revision: &str) -> Result<(), SemanticCodeError> {
    super::reconciliation::validate_sql_source_revision(revision)
}

/// `reconciliation_codec::validate_reconciliation_checkpoint`.
pub fn validate_reconciliation_checkpoint(
    checkpoint: &SemanticSourceReconciliationCheckpoint,
) -> Result<(), SemanticCodeError> {
    super::reconciliation_codec::validate_reconciliation_checkpoint(checkpoint)
}

/// `reconciliation_codec::encode_reconciliation_checkpoint`.
pub fn encode_reconciliation_checkpoint(
    checkpoint: &SemanticSourceReconciliationCheckpoint,
) -> Result<Vec<u8>, SemanticCodeError> {
    super::reconciliation_codec::encode_reconciliation_checkpoint(checkpoint)
}

/// `reconciliation_codec::decode_reconciliation_checkpoint`.
pub fn decode_reconciliation_checkpoint(
    encoded: &[u8],
) -> Result<SemanticSourceReconciliationCheckpoint, SemanticCodeError> {
    super::reconciliation_codec::decode_reconciliation_checkpoint(encoded)
}

/// `refresh::ensure_newer_source_revision`.
pub fn ensure_newer_source_revision(
    current: &str,
    replacement: &str,
) -> Result<(), SemanticCodeError> {
    super::refresh::ensure_newer_source_revision(current, replacement)
}

/// `stage::stage_intent_key`.
pub fn stage_intent_key(intent: &SemanticStageIntent) -> String {
    super::stage::stage_intent_key(intent)
}

/// `stage::stage_receipt_index_key`.
pub fn stage_receipt_index_key(receipt_digest: SemanticDigest) -> String {
    super::stage::stage_receipt_index_key(receipt_digest)
}

/// `stage::stage_intent_outbox`.
pub fn stage_intent_outbox(
    intent: &SemanticStageIntent,
) -> Result<MutationOutboxIntent, SemanticCodeError> {
    super::stage::stage_intent_outbox(intent)
}

/// `stage::stage_receipt_headers`.
pub fn stage_receipt_headers(transition: &SemanticStageTransition) -> BTreeMap<String, String> {
    super::stage::stage_receipt_headers(transition)
}

/// `tombstone::is_reconciled_sql_tombstone`.
pub fn is_reconciled_sql_tombstone(
    transition: &SemanticStageTransition,
    lease: Option<&MutationOutboxLease>,
) -> Result<bool, SemanticCodeError> {
    super::tombstone::is_reconciled_sql_tombstone(transition, lease)
}

/// `tombstone::reconciliation_tombstone_input_digest`.
pub fn reconciliation_tombstone_input_digest(
    source_entity_id: &str,
    source_revision: &str,
    complete_snapshot_receipt_digest: SemanticDigest,
) -> SemanticDigest {
    super::tombstone::reconciliation_tombstone_input_digest(
        source_entity_id,
        source_revision,
        complete_snapshot_receipt_digest,
    )
}

/// `activation::live_transition`.
pub fn live_transition(
    current: &SemanticBinding,
) -> Result<SemanticBindingStateTransition, SemanticCodeError> {
    super::activation::live_transition(current)
}

/// `binding::demote_prior_live_binding_in_write`.
pub fn demote_prior_live_binding_in_write(
    rows: &AdmittedOwnerWrite<'_, SemanticIndexOwner>,
    tenant: &str,
    binding: &str,
    generation: u64,
) -> Result<(), SemanticCodeError> {
    super::binding::demote_prior_live_binding_in_write(rows, tenant, binding, generation)
}

/// `predecessor::validate_six_checkpoint_write`.
pub fn validate_six_checkpoint_write(
    rows: &AdmittedOwnerWrite<'_, SemanticIndexOwner>,
    tenant: &str,
    binding: &str,
    checkpoint: &SemanticGenerationCheckpoint,
) -> Result<(), SemanticCodeError> {
    super::predecessor::validate_six_checkpoint_write(rows, tenant, binding, checkpoint)
}

/// `door::mutation_digest_from_batch`.
pub fn mutation_digest_from_batch(batch: &MutationBatch) -> Result<SemanticDigest, String> {
    super::door::mutation_digest_from_batch(batch)
}

/// `door::serving_identity`.
pub fn serving_identity(
    tenant: &str,
    binding: &str,
) -> Result<MutationScopeIdentity, SemanticCodeError> {
    super::door::serving_identity(tenant, binding)
}

/// `door::scope_identity`.
pub fn scope_identity(
    tenant: &str,
    resource: &str,
    incarnation: &str,
) -> Result<MutationScopeIdentity, SemanticCodeError> {
    super::door::scope_identity(tenant, resource, incarnation)
}
