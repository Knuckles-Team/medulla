//! Engine-native, governed unit of external change.
//!
//! [`ChangeEnvelope`] embeds the universal [`MutationBatch`] rather than defining
//! another graph-mutation language. Its additional rows are the source material
//! that must share the batch commit point: blobs, features, located evidence,
//! policy, lineage, content version, outbox, and a typed cursor.

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

use crate::mutation_batch::MutationBatch;
// MEDULLA-CONTRACT-R076.3 row 8: the self-contained leaf items moved down; the
// envelope aggregate, its validation, drafts and material class stay and reach
// the leaves through the dependency edge.
use medulla_protocol_contracts::change_envelope::{
    BlobReference, ChangeCursor, ContentVersion, ContentVersionPosition, CursorPosition,
    EvidenceRecord, FeatureRecord, LineageRecord, PolicyRecord, PrivacyAttestation,
};
use medulla_protocol_contracts::error_registry;

mod draft;
pub use draft::{ChangeEnvelopeDraft, ChangeMutationDraft};
use medulla_protocol_value_rules::change_envelope::material::MaterialClass;
use medulla_protocol_value_rules::change_envelope::material::TextRule;

/// Whether `value` passes the repository-snapshot material rule (no host
/// identity: absolute host paths, file URIs, e-mail addresses). Producers of
/// repository-snapshot envelopes use it to redact a value before lowering
/// instead of having the whole envelope refused.
pub fn admits_repository_text(value: &str) -> bool {
    medulla_protocol_value_rules::change_envelope::material::validate_repository_text(value).is_ok()
}

/// Whether `value` passes the caller-attested material rule. Engine producers
/// that commit through the public envelope method use it to redact a value
/// before lowering instead of having the whole envelope refused.
pub fn admits_attested_text(value: &str) -> bool {
    medulla_protocol_value_rules::change_envelope::material::validate_attested_text(value).is_ok()
}

/// Whether `value` passes the strict rule for node ids and property keys.
pub fn admits_identifier(value: &str) -> bool {
    validate_safe_text(value).is_ok()
}

pub const CHANGE_ENVELOPE_VERSION: u16 = 1;

/// The longest node id a refusal repeats.
const MAX_NAMED_NODE_BYTES: usize = 512;

/// Server cap on the number of envelopes one `ApplyChangeEnvelopes` batch may carry.
/// A larger batch is rejected with a typed error before any transaction opens. The
/// per-envelope nested-MessagePack privacy/size limits still apply individually to
/// every envelope. Lives in `medulla-types` so both the request boundary and the durable
/// commit kernel share ONE bound.
pub const MAX_ENVELOPES_PER_BATCH: usize = 1024;

/// The relationship of the edge from a new fact to the fact it supersedes
/// (MEDULLA-REPO-INGEST-R002.651.2).
pub const SUPERSEDES: &str = "supersedes";

/// The two methods that record one supersession in an envelope batch, in order: the
/// `supersedes` edge from the new fact to the old one, then the mark on the old
/// fact (MEDULLA-REPO-INGEST-R002.651.2). Both ride the envelope's one transaction.
pub fn supersession_methods(
    supersession: &medulla_ingestion_types::ingest_capabilities::Supersession,
) -> Result<[crate::protocol::Method; 2], String> {
    use crate::protocol::Method;
    let encode = |value: serde_json::Value| {
        rmp_serde::to_vec_named(&value).map_err(|error| error.to_string())
    };
    Ok([
        Method::AddEdge {
            source_id: supersession.new_fact.clone(),
            target_id: supersession.old_fact.clone(),
            properties_msgpack: encode(serde_json::json!({
                "relationship": SUPERSEDES,
                "envelope_id": supersession.envelope_id,
            }))?,
        },
        Method::CompareAndSetNodeFields {
            node_id: supersession.old_fact.clone(),
            conditions_msgpack: encode(serde_json::json!({}))?,
            updates_msgpack: encode(serde_json::json!({
                "superseded": true,
                "superseded_by": supersession.new_fact,
                "superseded_in": supersession.envelope_id,
            }))?,
        },
    ])
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct ChangeEnvelope {
    pub schema_version: u16,
    pub envelope_id: String,
    pub mutation: MutationBatch,
    pub content_version: ContentVersion,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cursor: Option<ChangeCursor>,
    #[serde(default)]
    pub blobs: Vec<BlobReference>,
    #[serde(default)]
    pub features: Vec<FeatureRecord>,
    #[serde(default)]
    pub evidence: Vec<EvidenceRecord>,
    #[serde(default)]
    pub policies: Vec<PolicyRecord>,
    #[serde(default)]
    pub lineage: Vec<LineageRecord>,
    pub privacy: PrivacyAttestation,
    /// How inline material values are screened for host identity (EH-280).
    /// Absent on the wire means `Attested`, so every existing envelope keeps
    /// its exact serialized form and digest.
    #[serde(default, skip_serializing_if = "MaterialClass::is_attested")]
    pub material_class: MaterialClass,
    /// GOC-03 — the [`crate::commit_descriptor::CommitDescriptor::commit_seq`]
    /// this envelope's mutation was published under, once the durable
    /// commit-descriptor index is wired into the commit path (GOC-03-W03/W05).
    /// Additive and optional so an envelope predating that wiring, or one whose
    /// surface does not yet register a commit-descriptor participant, remains
    /// valid; a populated value MUST be paired with `commit_descriptor_ref`
    /// (see `validate`) and must match a real descriptor recorded by the commit
    /// index — this module does not itself construct or verify that pairing.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub commit_seq: Option<u64>,
    /// Opaque `CommitDescriptor::commit_id` this envelope's mutation was
    /// published under. See `commit_seq`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub commit_descriptor_ref: Option<String>,
}

impl ChangeEnvelope {
    /// Validate the envelope for admission. Every refusal carries a declared
    /// error code (free-text refusals are classified as `INVALID_ARGUMENT`), so
    /// the served path never reduces it to an unclassified `INTERNAL`
    /// (spec: MEDULLA-DURABLE-KERNEL-R043.8).
    pub fn validate(&self) -> Result<(), String> {
        validation::validate_change_envelope(self)
            .map_err(|refusal| error_registry::classify_refusal("INVALID_ARGUMENT", "", &refusal))
    }
}

mod validation {
    use super::*;
    use medulla_protocol_value_rules::change_envelope::material::TextRule;

    // CXA-MEDULLA-03 refactor: `validate` was CCN 90 as one flat sequence of ~20
    // independent must-all-pass checks. A `match`-dispatch's arms collapse to
    // ~1 CCN regardless of arm count (mutually exclusive, no `?` needed at the
    // call site -- confirmed on the sibling `apply_txn_op`/`try_handle`
    // dispatchers in this same lane), but a linear AND-chain of fallible steps
    // has no such shortcut: each step needs its own `?` (or equivalent early
    // return) wherever it lives, so flattening 20 `?`s into one function keeps
    // CCN ~20 however they are named. The fix here is a small TREE instead: a
    // few phase functions of ~4-6 `?`-calls each, called from `validate`
    // itself (5 phases, CCN 6), each phase covering an independent group of
    // the original checks (identity/text/content/material/operations). Every
    // leaf below is the ORIGINAL check's body verbatim, moved, not rewritten
    // -- same conditions, same Err strings, same order.
    pub(super) fn validate_change_envelope(envelope: &ChangeEnvelope) -> Result<(), String> {
        validate_identity(envelope)?;
        validate_text_and_context(envelope)?;
        validate_content(envelope)?;
        validate_material(envelope)?;
        validate_operations(envelope)?;
        Ok(())
    }

    fn validate_identity(envelope: &ChangeEnvelope) -> Result<(), String> {
        validate_schema_version(envelope)?;
        // A maintenance write is the store's own and is never a caller's to state.
        if envelope.mutation.is_maintenance() {
            return Err(
                "a change envelope carries a caller's operation, not a maintenance write"
                    .to_string(),
            );
        }
        envelope.mutation.validate()?;
        validate_envelope_id(envelope)?;
        validate_principal(envelope)?;
        Ok(())
    }

    fn validate_schema_version(envelope: &ChangeEnvelope) -> Result<(), String> {
        if envelope.schema_version != CHANGE_ENVELOPE_VERSION {
            return Err(format!(
                "unsupported ChangeEnvelope version {} (expected {})",
                envelope.schema_version, CHANGE_ENVELOPE_VERSION
            ));
        }
        Ok(())
    }

    fn validate_envelope_id(envelope: &ChangeEnvelope) -> Result<(), String> {
        if envelope.envelope_id.trim().is_empty() {
            return Err("change envelope_id must not be empty".to_string());
        }
        Ok(())
    }

    // NOTE (CXA-MEDULLA-03 finding, documented in the lane report, not fixed here):
    // this recheck is unreachable in practice. `self.mutation.validate()?` in
    // `validate_identity` runs FIRST and already enforces a STRICTLY narrower
    // "principal:sha256:" + 64-lowercase-hex acceptance set
    // (`crate::mutation_batch::MutationBatch::validate`), so any principal
    // that clears that gate always clears this one too; no input can produce
    // either Err below. Kept verbatim (not deleted): not "genuinely dead" per
    // the 5-evidence-check bar, and this lane's brief forbids fixing bugs
    // found inside a behaviour-preserving refactor commit regardless.
    fn validate_principal(envelope: &ChangeEnvelope) -> Result<(), String> {
        let principal_digest = envelope
            .mutation
            .serving_principal()
            .strip_prefix("principal:sha256:")
            .ok_or_else(|| "durable mutation principal must be an opaque sha256 id".to_string())?;
        validate_digest("sha256", principal_digest)?;
        Ok(())
    }

    fn validate_text_and_context(envelope: &ChangeEnvelope) -> Result<(), String> {
        validate_core_text_fields(envelope)?;
        validate_outbox(envelope)?;
        Ok(())
    }

    fn validate_core_text_fields(envelope: &ChangeEnvelope) -> Result<(), String> {
        // MutationBatch v1 carries `identity: MutationScopeIdentity`, so the tenant and
        // graph names are no longer free-form strings reachable from here. `ScopeTenantId`
        // and `LogicalName` enforce the same persistence privacy policy this scan
        // applies -- both the path- and address-shaped forms -- inside `new()`, and on
        // deserialize via `impl_validated_deserialize!`. Scanning them again here would
        // be a second, weaker authority for a rule the constructor owns, so only the
        // fields that are still free-form text are checked.
        for value in [
            envelope.envelope_id.as_str(),
            envelope.mutation.batch_id.as_str(),
            envelope.mutation.idempotency_key(),
        ] {
            validate_safe_text(value)?;
        }
        Ok(())
    }

    // `validate_optional_context_fields` is DELETED, not moved: the three
    // free-form `Option<String>` fields it scanned -- `purpose`,
    // `policy_fingerprint`, `trace_id` -- no longer exist. `MutationEnvelope`
    // replaced them with `purpose_kind` (a closed token), `purpose_resource`
    // (a `ResourceId` that `AuthorityContext::validate` additionally forces to
    // EQUAL the scope's own id), `policy_revision`/`policy_digest`, and a
    // `trace_id` that is an `OpaqueId`. Every one of them is constrained by its
    // own type and by the context digest, so a path- or address-shaped value is
    // unrepresentable rather than merely scanned for -- the same reason the
    // tenant and graph names left this scan when they became newtypes. See
    // `a_context_purpose_cannot_be_free_form_text` for the structural proof.

    fn validate_outbox(envelope: &ChangeEnvelope) -> Result<(), String> {
        for intent in &envelope.mutation.outbox {
            validate_safe_text(&intent.topic)?;
            validate_safe_text(&intent.key)?;
            for (key, value) in &intent.headers {
                validate_safe_text(key)?;
                validate_safe_text(value)?;
            }
            validate_outbox_payload(intent)?;
        }
        Ok(())
    }

    /// The payload of one outbox intent. The graph-source wakeup of a semantic binding carries
    /// the canonical CBOR of its typed intent, which has no free text: it is decoded and
    /// validated by its own codec. Every other topic carries MessagePack JSON and is screened.
    fn validate_outbox_payload(
        intent: &medulla_mutation_types::mutation_scope::MutationOutboxIntent,
    ) -> Result<(), String> {
        if intent.topic == medulla_index_types::semantic_index::SEMANTIC_SOURCE_DIRTY_TOPIC {
            return medulla_index_types::semantic_index::SemanticSourceDirtyIntent::from_canonical_cbor(
                &intent.payload,
            )
            .map(|_| ())
            .map_err(|_| {
                "INVALID_ARGUMENT: the source-dirty outbox payload must be a valid canonical intent"
                    .to_string()
            });
        }
        validate_msgpack_privacy(&intent.payload)
    }

    fn validate_content(envelope: &ChangeEnvelope) -> Result<(), String> {
        validate_content_version(envelope)?;
        validate_privacy(envelope)?;
        validate_commit_descriptor(envelope)?;
        validate_cursor(envelope)?;
        validate_source_version(envelope)?;
        Ok(())
    }

    fn validate_content_version(envelope: &ChangeEnvelope) -> Result<(), String> {
        if envelope.content_version.object_id.trim().is_empty() {
            return Err(format!(
                "{}: change content object_id must not be empty",
                medulla_method_contract::contract::ServerErrorCode::EnvelopeSourceMissing.as_str()
            ));
        }
        validate_safe_text(&envelope.content_version.object_id)?;
        validate_digest(
            &envelope.content_version.digest_algorithm,
            &envelope.content_version.digest,
        )?;
        if let Some(previous) = &envelope.content_version.previous_digest {
            validate_digest(&envelope.content_version.digest_algorithm, previous)?;
            if previous == &envelope.content_version.digest {
                return Err("content version cannot replace itself".to_string());
            }
        }
        Ok(())
    }

    fn validate_privacy(envelope: &ChangeEnvelope) -> Result<(), String> {
        if envelope.privacy.policy_version.trim().is_empty()
            || envelope.privacy.sanitizer_version.trim().is_empty()
        {
            return Err("privacy policy and sanitizer versions are required".to_string());
        }
        validate_digest("sha256", &envelope.privacy.sanitized_payload_digest)?;
        Ok(())
    }

    fn validate_commit_descriptor(envelope: &ChangeEnvelope) -> Result<(), String> {
        match (envelope.commit_seq, &envelope.commit_descriptor_ref) {
            (Some(_), None) | (None, Some(_)) => {
                return Err(
                    "commit_seq and commit_descriptor_ref must be set together or both absent"
                        .to_string(),
                );
            }
            (Some(0), Some(_)) => {
                return Err("commit_seq must be non-zero when present".to_string());
            }
            (Some(_), Some(commit_descriptor_ref)) => {
                validate_safe_text(commit_descriptor_ref)?;
            }
            (None, None) => {}
        }
        Ok(())
    }

    fn validate_cursor(envelope: &ChangeEnvelope) -> Result<(), String> {
        if let Some(cursor) = &envelope.cursor {
            if cursor.source.trim().is_empty() {
                return Err("cursor source must not be empty".to_string());
            }
            validate_safe_text(&cursor.source)?;
            validate_safe_text(&cursor.partition)?;
            if let CursorPosition::Opaque { cursor_type, value } = &cursor.position {
                validate_safe_text(cursor_type)?;
                validate_safe_text(value)?;
            }
        }
        Ok(())
    }

    fn validate_source_version(envelope: &ChangeEnvelope) -> Result<(), String> {
        match &envelope.content_version.source_version {
            ContentVersionPosition::Opaque {
                version_type,
                value,
            } => {
                validate_safe_text(version_type)?;
                validate_safe_text(value)?;
            }
            ContentVersionPosition::Sequence(_) | ContentVersionPosition::TimestampMillis(_) => {}
        }
        Ok(())
    }

    // Governance proof is not optional: every materialized object's ACL row
    // must be present in the same envelope and therefore the same commit.
    fn validate_material(envelope: &ChangeEnvelope) -> Result<(), String> {
        let governed = validate_policies(envelope)?;
        let mut required_governance = BTreeSet::from([envelope.content_version.object_id.as_str()]);
        validate_blobs(envelope)?;
        validate_evidence(envelope, &mut required_governance)?;
        validate_features(envelope, &mut required_governance)?;
        validate_lineage(envelope, &mut required_governance)?;
        validate_governance_proof(&governed, &required_governance)?;
        Ok(())
    }

    fn validate_policies(envelope: &ChangeEnvelope) -> Result<BTreeSet<&str>, String> {
        let mut governed = BTreeSet::new();
        for policy in &envelope.policies {
            validate_one_policy(envelope, policy)?;
            governed.insert(policy.object_id.as_str());
        }
        Ok(governed)
    }

    fn validate_one_policy(envelope: &ChangeEnvelope, policy: &PolicyRecord) -> Result<(), String> {
        if policy.tenant != envelope.mutation.identity.tenant().as_str() {
            return Err("policy tenant does not match mutation tenant".to_string());
        }
        if !policy_required_fields_present(policy) {
            return Err(
                "policy object, classification, and policy version are required".to_string(),
            );
        }
        validate_safe_text(&policy.object_id)?;
        validate_safe_text(&policy.policy_id)?;
        validate_safe_text(&policy.classification)?;
        validate_safe_text(&policy.policy_version)?;
        validate_safe_text(&policy.retention_policy)?;
        validate_digest("sha256", &policy.subject_set_digest)?;
        Ok(())
    }

    fn validate_blobs(envelope: &ChangeEnvelope) -> Result<(), String> {
        for blob in &envelope.blobs {
            if blob.blob_id.trim().is_empty() || blob.media_type.trim().is_empty() {
                return Err("blob identity and media type are required".to_string());
            }
            validate_safe_text(&blob.blob_id)?;
            validate_safe_text(&blob.media_type)?;
            validate_digest(&blob.digest_algorithm, &blob.digest)?;
        }
        Ok(())
    }

    fn validate_evidence<'a>(
        envelope: &'a ChangeEnvelope,
        required_governance: &mut BTreeSet<&'a str>,
    ) -> Result<(), String> {
        for evidence in &envelope.evidence {
            validate_safe_text(&evidence.evidence_id)?;
            validate_safe_text(&evidence.object_id)?;
            validate_safe_text(&evidence.modality)?;
            required_governance.insert(evidence.object_id.as_str());
            validate_digest("sha256", &evidence.content_digest)?;
            validate_msgpack_privacy(&evidence.locus_msgpack)?;
        }
        Ok(())
    }

    fn validate_features<'a>(
        envelope: &'a ChangeEnvelope,
        required_governance: &mut BTreeSet<&'a str>,
    ) -> Result<(), String> {
        for feature in &envelope.features {
            validate_safe_text(&feature.feature_id)?;
            validate_safe_text(&feature.object_id)?;
            validate_safe_text(&feature.kind)?;
            validate_safe_text(&feature.model_version)?;
            required_governance.insert(feature.object_id.as_str());
            validate_msgpack_privacy(&feature.value_msgpack)?;
        }
        Ok(())
    }

    fn validate_lineage<'a>(
        envelope: &'a ChangeEnvelope,
        required_governance: &mut BTreeSet<&'a str>,
    ) -> Result<(), String> {
        for lineage in &envelope.lineage {
            validate_safe_text(&lineage.lineage_id)?;
            validate_safe_text(&lineage.object_id)?;
            validate_safe_text(&lineage.transform_name)?;
            validate_safe_text(&lineage.transform_version)?;
            required_governance.insert(lineage.object_id.as_str());
            validate_digest("sha256", &lineage.source_artifact_digest)?;
            for digest in &lineage.parent_content_digests {
                validate_digest("sha256", digest)?;
            }
        }
        Ok(())
    }

    fn validate_operations(envelope: &ChangeEnvelope) -> Result<(), String> {
        let rule = envelope.material_class.value_rule();
        for operation in &envelope.mutation.operations {
            validate_operation(&operation.method, rule)
                .map_err(|error| at_operation(named(operation), &error))?;
        }
        Ok(())
    }

    /// An operation by its place and by the node it writes, so that the writer of many finds the
    /// one that was refused. An id that itself fails the rule for identifiers is not repeated.
    fn named(operation: &crate::mutation_batch::MutationOperation) -> String {
        use crate::protocol::Method;
        let node = match &operation.method {
            Method::AddNode { node_id, .. } | Method::CompareAndSetNodeFields { node_id, .. } => {
                node_id
            }
            Method::AddEdge { source_id, .. } => source_id,
            _ => return operation.ordinal.to_string(),
        };
        if node.len() > MAX_NAMED_NODE_BYTES
            || node.chars().any(char::is_control)
            || validate_safe_text(node).is_err()
        {
            return operation.ordinal.to_string();
        }
        format!("{} on {node}", operation.ordinal)
    }

    /// Name the refusing operation without hiding a declared error code: the
    /// code must stay first so `Response::err` keeps it on the wire.
    fn at_operation(ordinal: impl std::fmt::Display, error: &str) -> String {
        match error.split_once(": ") {
            Some((code, detail)) if error_registry::declared_error_code(code) => {
                format!("{code}: operation {ordinal}: {detail}")
            }
            _ => format!("operation {ordinal}: {error}"),
        }
    }

    fn validate_operation(method: &crate::protocol::Method, rule: TextRule) -> Result<(), String> {
        // Carrier methods must never unwrap engine-internal or native operations.
        if let Some(refusal) = method.carrier_refusal_message() {
            return Err(refusal);
        }
        use crate::protocol::Method;
        match method {
            Method::AddNode {
                node_id,
                properties_msgpack,
            } => validate_op_add_node(node_id, properties_msgpack, rule),
            Method::AddEdge {
                source_id,
                target_id,
                properties_msgpack,
            } => validate_op_add_edge(source_id, target_id, properties_msgpack, rule),
            Method::RemoveNode { node_id } => validate_safe_text(node_id),
            Method::CompareAndSetNodeFields {
                node_id,
                conditions_msgpack,
                updates_msgpack,
            } => validate_op_compare_and_set(node_id, conditions_msgpack, updates_msgpack, rule),
            Method::RemoveEdge {
                source_id,
                target_id,
                ..
            } => validate_op_remove_edge(source_id, target_id),
            _ => Ok(()),
        }
    }
}

fn policy_required_fields_present(policy: &PolicyRecord) -> bool {
    !policy.object_id.trim().is_empty()
        && !policy.classification.trim().is_empty()
        && !policy.policy_version.trim().is_empty()
}

fn validate_governance_proof(
    governed: &BTreeSet<&str>,
    required_governance: &BTreeSet<&str>,
) -> Result<(), String> {
    if let Some(missing) = required_governance.difference(governed).next() {
        return Err(format!(
            "ChangeEnvelope has no policy proof for material object '{missing}'"
        ));
    }
    Ok(())
}

fn validate_op_add_node(
    node_id: &str,
    properties_msgpack: &[u8],
    rule: TextRule,
) -> Result<(), String> {
    validate_safe_text(node_id)?;
    validate_msgpack_material(properties_msgpack, rule)?;
    validate_harness_component_write(node_id, properties_msgpack)?;
    Ok(())
}

/// MEDULLA-ORCH-VOCAB-R801.4 — the evidence refusals of a versioned
/// harness-component write carried by this envelope: the version record
/// decodes strictly (closed kind set, typed evidence and interval checks)
/// and carries its bitemporal transaction stamp (the generated client stamps
/// it — MEDULLA-DURABLE-KERNEL-R078/R081). Non-harness AddNode ops pass through.
fn validate_harness_component_write(
    node_id: &str,
    properties_msgpack: &[u8],
) -> Result<(), String> {
    let props =
        medulla_types::msgpack::decode_property_object(properties_msgpack).unwrap_or_default();
    if !medulla_work_types_orchestration::orchestration::is_harness_component_write(&props) {
        return Ok(());
    }
    let refuse =
        |refusal: medulla_work_types_orchestration::orchestration::HarnessComponentRefusal,
         detail: String| { format!("{}: {}", refusal.code(), detail) };
    let record = medulla_work_types_orchestration::orchestration::decode_component_write(&props)
        .map_err(|refusal| refuse(refusal, "harness component version record".to_string()))?;
    if record.node_id() != node_id {
        return Err(refuse(
            medulla_work_types_orchestration::orchestration::HarnessComponentRefusal::ContentDigestMismatch,
            format!(
                "node id '{node_id}' does not match the record's content address '{}'",
                record.node_id()
            ),
        ));
    }
    record
        .validate()
        .map_err(|refusal| refuse(refusal, format!("component '{}'", record.component_id)))?;
    if medulla_work_types_orchestration::orchestration::component_tx_stamp(&props).is_none() {
        return Err(refuse(
            medulla_work_types_orchestration::orchestration::HarnessComponentRefusal::WithoutStamp,
            format!(
                "harness component version '{}' must carry its transaction-time stamp `tx_from`",
                record.node_id()
            ),
        ));
    }
    Ok(())
}

fn validate_op_add_edge(
    source_id: &str,
    target_id: &str,
    properties_msgpack: &[u8],
    rule: TextRule,
) -> Result<(), String> {
    validate_safe_text(source_id)?;
    validate_safe_text(target_id)?;
    validate_msgpack_material(properties_msgpack, rule)?;
    Ok(())
}

fn validate_op_compare_and_set(
    node_id: &str,
    conditions_msgpack: &[u8],
    updates_msgpack: &[u8],
    rule: TextRule,
) -> Result<(), String> {
    validate_safe_text(node_id)?;
    validate_msgpack_material(conditions_msgpack, rule)?;
    validate_msgpack_material(updates_msgpack, rule)?;
    Ok(())
}

fn validate_op_remove_edge(source_id: &str, target_id: &str) -> Result<(), String> {
    validate_safe_text(source_id)?;
    validate_safe_text(target_id)?;
    Ok(())
}

fn validate_digest(algorithm: &str, digest: &str) -> Result<(), String> {
    if !algorithm.eq_ignore_ascii_case("sha256") {
        return Err("only sha256 content digests are supported".to_string());
    }
    if digest.len() != 64 || !digest.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err("content digest must be 64 hexadecimal characters".to_string());
    }
    Ok(())
}

fn validate_safe_text(value: &str) -> Result<(), String> {
    let lower = value.to_ascii_lowercase();
    if value.contains('@')
        || value.contains('\\')
        || lower.contains("/home/")
        || lower.contains("/users/")
        || lower.contains("/mnt/")
        || lower.contains("file://")
    {
        return Err(
            "INVALID_ARGUMENT: persistence privacy policy rejected an identifier or key \
             containing '@', '\\', a host path or a file URI"
                .to_string(),
        );
    }
    Ok(())
}

/// Screen every string VALUE with `rule` and every object KEY with the strict
/// rule (keys are engine-chosen property names in every material class).
fn validate_json_material(value: &serde_json::Value, rule: TextRule) -> Result<(), String> {
    match value {
        serde_json::Value::String(text) => rule(text),
        serde_json::Value::Array(values) => {
            for value in values {
                validate_json_material(value, rule)?;
            }
            Ok(())
        }
        serde_json::Value::Object(values) => {
            for (key, value) in values {
                validate_safe_text(key)?;
                validate_json_material(value, rule)?;
            }
            Ok(())
        }
        _ => Ok(()),
    }
}

fn validate_msgpack_material(bytes: &[u8], rule: TextRule) -> Result<(), String> {
    medulla_types::msgpack::validate_single_value(
        bytes,
        medulla_types::msgpack::MsgpackLimits::new(8 * 1024 * 1024, 200_000, 64),
    )
    .map_err(|_| {
        format!(
            "inline material must be bounded valid MessagePack JSON ({} bytes)",
            bytes.len()
        )
    })?;
    let value: serde_json::Value = rmp_serde::from_slice(bytes)
        .map_err(|_| "inline material must be valid MessagePack JSON".to_string())?;
    validate_json_material(&value, rule)
}

/// Caller-attested material (outbox, evidence, features): the attested
/// host-identity rule for values, the strict rule for keys.
fn validate_msgpack_privacy(bytes: &[u8]) -> Result<(), String> {
    validate_msgpack_material(
        bytes,
        medulla_protocol_value_rules::change_envelope::material::validate_attested_text,
    )
}

/// Test seam: the MessagePack privacy scan, for the white-box tests in
/// `medulla-protocol-types-tests`.
#[cfg(any(test, feature = "test-support"))]
pub fn validate_msgpack_privacy_for_test(bytes: &[u8]) -> Result<(), String> {
    validate_msgpack_privacy(bytes)
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct ChangeEnvelopeRecord {
    pub envelope: ChangeEnvelope,
    pub committed_at_ms: u64,
}
