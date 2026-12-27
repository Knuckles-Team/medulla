use serde::{Deserialize, Serialize};

use super::{
    BatchList, MutationCapability, MutationEnvelope, MutationOperation, MutationOutboxIntent,
    MutationOutboxRecord, MutationScope, MutationScopeIdentity,
};
use medulla_types_contract::contract::Digest256;

/// Reserved maintenance kind for one EH-557 replacement intent. Admission of
/// this shape still requires the private, verified Raft top-up transition.
pub const REPOSITORY_ENRICHMENT_TOP_UP_KIND: &str = "repository_enrichment_top_up";
/// How the incarnation of a graph begins that a stored batch created.
pub const DURABLE_INCARNATION_PREFIX: &str = "incarnation:durable:";
pub const REPOSITORY_ENRICHMENT_PENDING_TOPIC: &str = "repository.enrichment.pending";

/// Inputs already checked by the private Raft top-up transition. The old row
/// and policy sequence are bound into the maintenance subject, so a retry of a
/// different revision cannot masquerade as the same replacement parent.
pub struct RepositoryEnrichmentTopUp<'a> {
    pub old_delivery: &'a MutationOutboxRecord,
    pub policy_sequence: u64,
    pub revision_idempotency_key: &'a str,
    pub replacement_intent: MutationOutboxIntent,
    pub replacement_batch_id: &'a str,
    pub serving_principal: &'a str,
    pub graph_version: u64,
    pub placement_epoch: u64,
    pub fencing_token: u64,
    pub created_at_ms: u64,
}

/// Digest/version descriptor for authenticated authoritative graph material.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct MutationStateDescriptor {
    pub algorithm: String,
    pub digest: String,
    pub source_graph_version: u64,
    pub target_graph_version: u64,
}

/// Explicit OCC semantics captured before validation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub enum VersionExpectation {
    Graph(u64),
    Native(u64),
    /// Valid only for a capability-bearing reserved-system operation.
    Unversioned,
}

/// The commands whose meaning is a removal. One of which it is not certain belongs here.
pub const REMOVALS: [&str; 32] = [
    "CatalogRemove",
    "CleanupDevelopmentLane",
    "ClearGraph",
    "ClearLedger",
    "DecaySweep",
    "DeleteExchange",
    "DeleteGraph",
    "DocumentDelete",
    "DropContinuousQuery",
    "DropNamedGraph",
    "DropTrigger",
    "EvictBelow",
    "EvictLRU",
    "ForeignSourceDetach",
    "KvDelete",
    "MediaTombstone",
    "PlanMatViewDrop",
    "PruneByLifecycle",
    "RemoveEdge",
    "RemoveNode",
    "RemoveTriples",
    "RetentionCleanupRun",
    "RetireSealedRecord",
    "RevertChangeset",
    "StoredQueryRetire",
    "SupersedeEdge",
    "SweepExpired",
    "TsDeleteSeries",
    "TsEvict",
    "TxnRemoveEdge",
    "TxnRemoveNode",
    "UnshareForeignSource",
];

/// Universal, deterministic durable mutation unit.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct MutationBatch {
    pub schema_version: u16,
    /// Stable identity for status lookup and outbox correlation.
    pub batch_id: String,
    /// The admission header this batch is admitted under: verified caller
    /// authority for an operation, the store's own declaration for maintenance.
    pub envelope: MutationEnvelope,
    /// Exact tenant, typed logical owner, lifecycle generation, and digest.
    pub identity: MutationScopeIdentity,
    /// Catalog epoch used to resolve a placed owner.
    pub placement_epoch: u64,
    pub version_expectation: VersionExpectation,
    /// Lease/worker fencing epoch for work-driven writes.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fencing_token: Option<u64>,
    /// Present when operations are represented by a complete staged graph image.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub authoritative_state: Option<MutationStateDescriptor>,
    pub operations: BatchList<MutationOperation>,
    pub outbox: BatchList<MutationOutboxIntent>,
    /// Creation time supplied by the request boundary.
    pub created_at_ms: u64,
    /// The owning tenant named by an engine-internal graph create (MEDULLA-IDENTITY-R765.1):
    /// the durable `graph_meta` row of a tenant's storage graph records this tenant as its
    /// owner at creation. `None` for every other batch: the row's owner stays the
    /// `GraphType::Tenant` rule of the lifecycle row writer. Never read at runtime for a
    /// graph whose type is not `Tenant` -- an owner on another graph type is a record, not
    /// an access grant.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub graph_owner_tenant: Option<String>,
}

fn valid_top_up_subject(subject: &str) -> bool {
    subject
        .strip_prefix("outbox-replacement:")
        .is_some_and(|digest| Digest256::parse(digest).is_ok())
}

impl MutationBatch {
    /// The caller's verified tenant, from the envelope's authority. The store rebinds
    /// `identity` to its own scope before it writes a row, so `identity.tenant()` names the
    /// store there and never the caller. A batch without a caller's authority is an error.
    pub fn committing_tenant(&self) -> Result<&str, String> {
        self.envelope
            .operation()
            .map(|operation| operation.authority.tenant.as_str())
            .filter(|tenant| !tenant.is_empty())
            .ok_or_else(|| "committed MutationBatch carries no tenant authority".to_string())
    }

    /// Build the real ledger parent for a replacement intent. This constructor
    /// does not confer admission authority; the kernel's dedicated top-up path
    /// must verify the old delivery and revision in the same admitted write.
    pub fn repository_enrichment_top_up(
        input: RepositoryEnrichmentTopUp<'_>,
    ) -> Result<Self, String> {
        input.old_delivery.validate()?;
        if input.old_delivery.intent.topic != REPOSITORY_ENRICHMENT_PENDING_TOPIC
            || input.old_delivery.intent.key == input.replacement_intent.key
        {
            return Err("repository enrichment top-up requires a distinct pending source".into());
        }
        if input.replacement_intent.key != input.replacement_batch_id {
            return Err("repository enrichment replacement batch must name its new source".into());
        }
        let identity = input.old_delivery.identity.clone();
        if !matches!(identity.scope(), MutationScope::Graph { .. }) {
            return Err("repository enrichment replacement requires graph scope".into());
        }
        let ordinal = input.old_delivery.ordinal.to_be_bytes();
        let sequence = input.policy_sequence.to_be_bytes();
        let subject = Digest256::framed(
            b"eg/repository-enrichment-top-up-parent/v1",
            &[
                input.old_delivery.batch_id.as_bytes(),
                &ordinal,
                input.old_delivery.intent.key.as_bytes(),
                &input.old_delivery.intent.payload,
                &sequence,
            ],
        )?;
        let envelope = MutationEnvelope::maintenance(
            input.serving_principal,
            REPOSITORY_ENRICHMENT_TOP_UP_KIND,
            &format!("outbox-replacement:{subject}"),
            input.revision_idempotency_key,
        )?;
        let batch = Self {
            schema_version: medulla_mutation_types::mutation_scope::MUTATION_BATCH_VERSION,
            batch_id: input.replacement_batch_id.to_string(),
            envelope,
            identity,
            placement_epoch: input.placement_epoch,
            version_expectation: VersionExpectation::Graph(input.graph_version),
            fencing_token: Some(input.fencing_token),
            authoritative_state: None,
            operations: BatchList::default(),
            outbox: vec![input.replacement_intent].into(),
            created_at_ms: input.created_at_ms,
            graph_owner_tenant: None,
        };
        batch.validate()?;
        Ok(batch)
    }

    /// Exact reserved zero-operation parent shape. This is a description, not
    /// an authority grant: ordinary commit admission must refuse it.
    pub fn is_repository_enrichment_top_up(&self) -> bool {
        let MutationEnvelope::Maintenance(envelope) = &self.envelope else {
            return false;
        };
        self.has_top_up_parent_shape()
            && envelope.kind.as_str() == REPOSITORY_ENRICHMENT_TOP_UP_KIND
            && valid_top_up_subject(envelope.subject.as_str())
            && self.has_top_up_outbox_shape()
    }

    fn has_top_up_parent_shape(&self) -> bool {
        self.operations.is_empty()
            && self.authoritative_state.is_none()
            && matches!(self.identity.scope(), MutationScope::Graph { .. })
            && matches!(self.version_expectation, VersionExpectation::Graph(_))
            && self.placement_epoch > 0
            && self.fencing_token.is_some()
    }

    fn has_top_up_outbox_shape(&self) -> bool {
        self.outbox.len() == 1
            && self.outbox[0].topic == REPOSITORY_ENRICHMENT_PENDING_TOPIC
            && self.outbox[0].key == self.batch_id
            && self.outbox[0].headers.is_empty()
    }
    /// A batch that applies over its owner's native version with no placement
    /// epoch, fencing token or staged state -- the shape every native owner
    /// write shares. `content` is the batch's final operations and outbox.
    pub fn native(
        batch_id: &str,
        envelope: MutationEnvelope,
        identity: MutationScopeIdentity,
        version: u64,
        content: (
            impl Into<BatchList<MutationOperation>>,
            impl Into<BatchList<MutationOutboxIntent>>,
        ),
        created_at_ms: u64,
    ) -> Self {
        let (operations, outbox) = content;
        Self {
            schema_version: medulla_mutation_types::mutation_scope::MUTATION_BATCH_VERSION,
            batch_id: batch_id.to_string(),
            envelope,
            identity,
            placement_epoch: 0,
            version_expectation: VersionExpectation::Native(version),
            fencing_token: None,
            authoritative_state: None,
            operations: operations.into(),
            outbox: outbox.into(),
            created_at_ms,
            graph_owner_tenant: None,
        }
    }

    pub fn validate_identity(&self) -> Result<(), String> {
        self.identity.validate_digest()
    }

    /// Re-mint this batch's envelope over its CURRENT content.
    ///
    /// The compile path mints from final content by construction -- the outbox
    /// and operations are inputs to the mint, not things appended after it -- so
    /// production never needs this. A caller that assembles a batch in steps
    /// (every test fixture, and any future producer that legitimately builds its
    /// body incrementally) uses this to do exactly what the compile path does at
    /// the end: recompute the method identity and canonical payload digest FROM
    /// the batch's own operations, outbox and authoritative state.
    ///
    /// It cannot forge anything and it is not a bypass: it reads the body it is
    /// about to describe. What it prevents is the opposite defect --
    /// an envelope left covering bytes the batch no longer has, which
    /// `validate` refuses.
    ///
    /// A maintenance envelope covers no content and is left untouched.
    pub fn reseal_envelope(
        &mut self,
        method_schema_digest: medulla_types_contract::contract::Digest256,
    ) -> Result<(), String> {
        let content = super::BatchContent {
            operations: &self.operations,
            outbox: &self.outbox,
            authoritative_state: self.authoritative_state.as_ref(),
        };
        let resealed =
            super::CompiledOperation::for_content(&self.identity, content, method_schema_digest)?;
        let MutationEnvelope::Operation(envelope) = &mut self.envelope else {
            return Ok(());
        };
        envelope.method = resealed.method;
        envelope.method_schema_id = resealed.method_schema_id;
        envelope.method_schema_digest = resealed.method_schema_digest;
        envelope.canonical_payload_digest = resealed.canonical_payload_digest;
        envelope.outbox_digest = resealed.outbox_digest;
        Ok(())
    }

    /// The incarnation of a graph that this batch creates.
    ///
    /// The batch id alone would repeat: a caller who deletes a graph and creates it again under the
    /// first idempotency key sends the same id. The nonce of the attempt never repeats, and every
    /// replica reads the same one. A repeat without a deletion in between is a replay and creates
    /// nothing.
    pub fn created_incarnation(&self) -> Result<String, String> {
        let nonce = self
            .envelope
            .operation()
            .map(|operation| operation.authority.nonce);
        let digest = medulla_types_contract::contract::Digest256::framed(
            b"eg/graph-incarnation/v1",
            &[
                self.batch_id.as_bytes(),
                nonce.as_ref().map_or(&[][..], |nonce| nonce.as_bytes()),
                &self.created_at_ms.to_be_bytes(),
            ],
        )?;
        Ok(format!("{DURABLE_INCARNATION_PREFIX}{}", digest.to_hex()))
    }

    /// The caller-stable retry key, read through the envelope.
    ///
    /// It is deliberately NOT a field: RF-ADR-001 forbids two copies of one
    /// value, and the key lives inside the authority the replay identity is
    /// derived from. A batch and its identity therefore cannot disagree about
    /// which key the ledger row is under.
    pub fn idempotency_key(&self) -> &str {
        self.envelope.idempotency_key()
    }

    /// The principal the committing ledger requires -- for every domain, the
    /// store's serving principal. The verified CALLER is the outbox `actor`
    /// header (see `MutationBatchRecord::committing_actor`), never this.
    pub fn serving_principal(&self) -> &str {
        self.envelope.serving_principal()
    }

    /// Whether this commit may write governance records (MEDULLA-IDENTITY-R760.8).
    pub fn record_writes(&self) -> medulla_mutation_types::governance_record::RecordWrites {
        self.envelope.record_writes()
    }

    /// Mark whether this commit may write governance records (MEDULLA-IDENTITY-R760.8).
    pub fn mark_record_writes(
        &mut self,
        records: medulla_mutation_types::governance_record::RecordWrites,
    ) {
        self.envelope.mark_record_writes(records);
    }

    /// True when the meaning of a command of this batch is that something goes. What it replaces
    /// goes with it at once, too (MEDULLA-FEDERATED-QUERY-R768.7).
    pub fn is_removal(&self) -> bool {
        let mut operations = self.operations.iter();
        operations.any(|operation| operation.method.is_removal())
    }

    /// True when this batch is an owner-maintenance write (RF-RULING-005).
    pub fn is_maintenance(&self) -> bool {
        self.envelope.is_maintenance()
    }

    /// Capabilities verified at admission; `None` for a maintenance write, which
    /// has no caller to have verified anything about.
    pub fn verified_capabilities(&self) -> Option<&std::collections::BTreeSet<MutationCapability>> {
        self.envelope.verified_capabilities()
    }
}
