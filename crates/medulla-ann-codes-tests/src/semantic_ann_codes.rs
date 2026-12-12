//! White-box tests of `medulla_ann_codes::semantic_ann_codes`, one module per
//! concern. This module gathers, once, every item of the code tier the tests
//! name: its public surface, and its crate-private surface through the
//! `test_access` seam.

use medulla_ann_codes::semantic_ann_codes::reconciliation::{
    SemanticSourceReconciliationCheckpoint, SemanticSourceReconciliationPhase,
};
use medulla_ann_codes::semantic_ann_codes::semantic_source_reconciliation_machine::SemanticSourceReconciliationEvent;
use medulla_ann_codes::semantic_ann_codes::test_access::{
    advance_checkpoint_head, authoritative_generation_state, compare_source_revision,
    current_checkpoint_from_tables, decode_reconciliation_checkpoint,
    demote_prior_live_binding_in_write, encode, encode_reconciliation_checkpoint,
    ensure_newer_source_revision, is_reconciled_sql_tombstone, live_transition,
    mutation_digest_from_batch, persist_generation_checkpoint_update,
    persist_stage_artifact_with_lease, put_bytes_once, reconciliation_tombstone_input_digest,
    scope_identity, semantic_digest, serving_identity, stage_intent_key, stage_intent_outbox,
    stage_receipt_headers, stage_receipt_index_key, store_checkpoint,
    validate_reconciliation_checkpoint, validate_six_checkpoint_write,
    validate_sql_source_revision, BoundCodeRows, GenerationCoordinates, MetadataMutation,
    SemanticCodeStoreTestAccess, DIGEST_PART, SEMANTIC_RECONCILIATION_CHECKPOINT_ENTITY,
    SEMANTIC_RECONCILIATION_CHECKPOINT_MAGIC, SEMANTIC_RECONCILIATION_MAX_CURSOR_BYTES,
};
use medulla_ann_codes::semantic_ann_codes::{
    binding_owner_file_name as store_file_name, is_stage_intent_topic, stage_consumer,
    tenant_owner_file_name as tenant_store_file_name, ExistingTenantOwnerOpen,
    OperationAttribution, RefusalCause, SemanticCodeError, SemanticCodeStore,
    SemanticMutationReceipt, PROMOTION_BLOCKED, SEMANTIC_BINDING_STATE_TOPIC,
    SEMANTIC_STAGE_RECEIPT_TOPIC,
};

mod binding_lifecycle_tests;
mod lifecycle_refusal_tests;
mod promotion_tests;
mod reopen_tests;
mod revision_codec_tests;
mod s6_finalization_tests;
mod stage_pipeline_tests;
mod stage_refusal_tests;
mod tests;
mod write_door_tests;
