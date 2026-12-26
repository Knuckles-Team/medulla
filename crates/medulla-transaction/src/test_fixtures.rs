//! Shared mutation-batch fixtures: the admission machine's own tests and the
//! white-box suite in `medulla-transaction-tests` build their batches here.
//! Compiled only under `cfg(test)` or the `test-support` feature.

use medulla_mutation_types::mutation_scope::{
    DurabilityDomain, IncarnationId, LogicalName, MutationScopeIdentity, MutationSurface,
    ScopeTenantId, MUTATION_BATCH_VERSION,
};
use medulla_protocol_types::mutation_batch::{
    MutationBatch, MutationOperation, VersionExpectation,
};
use medulla_protocol_types::protocol::Method;

/// The serving principal every fixture batch is admitted under.
pub const PRINCIPAL: &str =
    "principal:sha256:aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";

/// A native blob-catalog scope identity for `tenant` at `incarnation`.
pub fn native_identity(tenant: &str, incarnation: &str) -> MutationScopeIdentity {
    MutationScopeIdentity::native(
        ScopeTenantId::new(tenant).unwrap(),
        DurabilityDomain::BlobStore,
        LogicalName::new("blob-catalog").unwrap(),
        IncarnationId::new(incarnation).unwrap(),
    )
    .unwrap()
}

/// The operation envelope a fixture batch carries.
///
/// The attempt nonce is server-minted, exactly as a producer's is: it is the
/// ATTEMPT identity, so two distinct batches in one scope must never share one,
/// and a retry of the SAME operation is a FRESH attempt over an unchanged stable
/// identity -- the case the kernel must replay.
pub fn operation_envelope(
    identity: &MutationScopeIdentity,
    batch_id: &str,
) -> medulla_protocol_types::mutation_batch::MutationEnvelope {
    let method = medulla_method_contract::contract::MethodId::new(
        medulla_protocol_types::mutation_batch::BATCH_COMPILED_METHODS,
    )
    .unwrap();
    medulla_protocol_types::mutation_batch::MutationEnvelope::for_scope(
        medulla_protocol_types::mutation_batch::CompiledScope {
            identity,
            actor: PRINCIPAL,
            serving_principal: PRINCIPAL,
            request_id: 1,
            idempotency_key: &format!("retry-{batch_id}"),
            nonce: medulla_method_contract::contract::Nonce::minted(),
            now_ms: 1,
        },
        medulla_protocol_types::mutation_batch::CompiledOperation {
            method_schema_id: medulla_protocol_types::mutation_batch::method_schema_id(&method)
                .unwrap(),
            method,
            method_schema_digest: medulla_method_contract::contract::Digest256::from_bytes(
                [1_u8; 32],
            ),
            canonical_payload_digest: medulla_method_contract::contract::Digest256::from_bytes(
                [2_u8; 32],
            ),
            outbox_digest: medulla_method_contract::contract::Digest256::from_bytes([2_u8; 32]),
        },
    )
    .unwrap()
}

/// One caller-operation batch on `identity`, admitted under `PRINCIPAL`.
///
/// The envelope is minted through the one public constructor, so a fixture
/// cannot become a second minting path: everything it does not name is this
/// deployment's documented constant, exactly as a producer with no verified
/// request carrier gets.
pub fn batch(identity: MutationScopeIdentity, batch_id: &str) -> MutationBatch {
    let envelope = operation_envelope(&identity, batch_id);
    let mut batch = MutationBatch {
        graph_owner_tenant: None,
        schema_version: MUTATION_BATCH_VERSION,
        batch_id: batch_id.to_string(),
        envelope,
        identity,
        placement_epoch: 0,
        version_expectation: VersionExpectation::Native(0),
        fencing_token: None,
        authoritative_state: None,
        operations: vec![MutationOperation {
            ordinal: 0,
            surface: MutationSurface::Other,
            domain: DurabilityDomain::BlobStore,
            method: Method::ApplyMutation {
                event_type: "blob_test".to_string(),
                query: "opaque".to_string(),
                idempotency_key: None,
            },
        }]
        .into(),
        outbox: Default::default(),
        created_at_ms: 1,
    };
    batch
        .reseal_envelope(medulla_method_contract::contract::Digest256::from_bytes(
            [1_u8; 32],
        ))
        .expect("a fixture batch reseals its envelope over its final body");
    batch
}

/// One committed batch record, the shape a replayed admission carries.
pub fn committed_record_fixture() -> medulla_protocol_types::mutation_batch::MutationBatchRecord {
    let identity = native_identity("admission-machine", "inc-1");
    let batch = batch(identity.clone(), "admission-machine-batch");
    medulla_protocol_types::mutation_batch::MutationBatchRecord {
        batch,
        identity,
        status: medulla_protocol_types::mutation_batch::MutationBatchStatus::Committed,
        committed_version: medulla_mutation_types::mutation_scope::CommittedVersion::None,
        result_msgpack: None,
        committed_at_ms: 1,
    }
}
