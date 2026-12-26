//! One admitted Agent Library write for a complete ConnectorPack catalog cut.

use std::collections::BTreeMap;

use medulla_agent_types::agent_template::{
    AgentTemplateEntry, AgentTemplateMutationKind, TemplateOrigin,
};
use medulla_agent_types::{
    agent_component::AgentComponentEntry, agent_component::AgentComponentMutationKind,
};
use medulla_catalog_types::{
    connector_pack::PackDisposition, connector_pack::PackDispositionCounts,
    connector_pack::PackHeadRef, connector_pack::PackHeadView, connector_pack::PackImportReceipt,
    connector_pack::PackImportRecord, connector_pack::PackImportResult,
    connector_pack::PackProjectionState, connector_pack::CONNECTOR_PACK_IMPORT_TOPIC,
    connector_pack::CONNECTOR_PACK_RESULT_SCHEMA_ID, connector_pack::MAX_PACK_ARCHIVE_BYTES,
};
use medulla_mutation_types::mutation_scope::DurabilityDomain;
use medulla_mutation_types::mutation_scope::MutationOutboxIntent;
use medulla_mutation_types::mutation_scope::MutationSurface;
use medulla_protocol_types::mutation_batch::MutationOperation;
use medulla_protocol_types::protocol::Method;
use medulla_types_contract::contract::Digest256;
use redb::ReadableTable;

use super::{ConnectorPackHeadRow, ConnectorPackMemberRow, ConnectorPackReleaseRow};
use crate::connector_pack::undecodable::ConnectorPackUndecodableExt;
use medulla_agent_types::agent_component::MAX_EVENT_REVISIONS;
use medulla_persistence_records::agent_component::component_tables;
use medulla_persistence_records::agent_component::events::revision_pages;
use medulla_persistence_records::agent_component::ComponentLayer;
use medulla_persistence_records::agent_library::validate_context;
use medulla_persistence_records::agent_library::AgentLibraryStore;
use medulla_persistence_records::agent_revision::apply_revision_rows;
use medulla_persistence_records::agent_revision::RevisionLayer;
use medulla_persistence_records::agent_template::{template_tables, TemplateLayer};
use medulla_persistence_records::connector_pack_rows::admitted::{
    PackOwnerWrite, PackWriteEffects, PackWriteIdentity, PackWriteJob, PackWriteStaged,
};
use medulla_persistence_records::connector_pack_rows::HoldEnd;
use medulla_persistence_records::connector_pack_rows::{apply_holders, ConnectorPackHolderCommit};

/// One component revision an import commits.
pub struct ConnectorPackComponentCommit {
    /// The component revision the import expects to replace.
    pub expected_revision: u64,
    /// Whether the revision publishes, retires, withdraws or republishes.
    pub kind: AgentComponentMutationKind,
    /// The revision's entry.
    pub entry: AgentComponentEntry,
}

/// One template revision an import commits with the components it pins
/// (MEDULLA-TYPED-PACKS-R106.14).
pub struct ConnectorPackTemplateCommit {
    /// The template revision the import expects to replace.
    pub expected_revision: u64,
    /// Whether the revision publishes, withdraws, republishes or retires.
    pub kind: AgentTemplateMutationKind,
    /// The revision's entry.
    pub entry: AgentTemplateEntry,
}

/// Every catalog-visible effect of one validated import, committed together.
pub struct ConnectorPackCommitPlan {
    /// The admitted mutation context of the import.
    pub context: medulla_agent_types::agent_library::AgentLibraryMutationContext,
    /// The head the import replaces, or `None` for a first import.
    pub expected_head: Option<PackHeadRef>,
    /// The import record the commit stores.
    pub record: PackImportRecord,
    /// The component revisions the import commits.
    pub components: Vec<ConnectorPackComponentCommit>,
    /// The agent templates the pack's prompts make.
    pub templates: Vec<ConnectorPackTemplateCommit>,
    /// The member rows of the new head.
    pub members: Vec<ConnectorPackMemberRow>,
    /// The body-holder rows of the committed revisions.
    pub holders: Vec<ConnectorPackHolderCommit>,
    /// How long the conformance evidence this import issues stands, in milliseconds: the
    /// resolved `conformance.evidence_ttl_ms` knob, read by the caller.
    pub evidence_ttl_ms: u64,
    /// The release summary this import activates (MEDULLA-TYPED-PACKS-R107.3); stored on
    /// the head so the next import diffs against it.
    pub release: Option<medulla_catalog_types::connector_pack::contract_version::PackRelease>,
    /// The contract diff the receipt reports (MEDULLA-TYPED-PACKS-R107.5).
    pub release_evidence: Option<medulla_catalog_types::connector_pack::PackReleaseEvidence>,
    /// The skill graph conformance report the receipt carries (MEDULLA-TYPED-PACKS-R700.5).
    pub conformance: Option<medulla_catalog_types::connector_pack::skill_graph::ConformanceReport>,
    /// The proof payloads whose digests verified against the registered prover
    /// backend at import; the receipt carries them (MEDULLA-LEAN-JUSTIFICATION-
    /// R005). Empty when the pack carries no proof payloads.
    pub proof_justifications: Vec<medulla_catalog_types::connector_pack::PackProofJustification>,
}

/// The one admitted commit of a complete ConnectorPack import, over the Agent Library store.
pub trait ConnectorPackCommitExt {
    /// Commit every catalog-visible effect of one validated import atomically.
    fn commit_connector_pack(
        &self,
        plan: ConnectorPackCommitPlan,
    ) -> Result<PackImportResult, String>;
}

impl ConnectorPackCommitExt for AgentLibraryStore {
    fn commit_connector_pack(
        &self,
        plan: ConnectorPackCommitPlan,
    ) -> Result<PackImportResult, String> {
        validate_plan(self, &plan)?;
        self.commit_joined_import(Box::new(ImportWrite {
            pack_digest: plan.record.pack_digest.to_hex(),
            plan,
        }))
    }
}

/// A checked plan as the library commits it, by itself or with other imports.
struct ImportWrite {
    plan: ConnectorPackCommitPlan,
    /// The digest of the pack in hex, which tells one import of a connector from another.
    pack_digest: String,
}

impl PackWriteJob<PackImportResult> for ImportWrite {
    fn context(&self) -> &medulla_agent_types::agent_library::AgentLibraryMutationContext {
        &self.plan.context
    }

    fn identity(&self) -> PackWriteIdentity<'_> {
        PackWriteIdentity {
            purpose: "connector-pack:import",
            kind: "connector-pack-import",
            slug: "connector-pack",
            subject: self.plan.record.connector.as_str(),
            revision: self
                .plan
                .expected_head
                .as_ref()
                .map_or(0, |head| head.binding_revision),
            discriminator: Some(&self.pack_digest),
            result_schema: CONNECTOR_PACK_RESULT_SCHEMA_ID,
            noun: "connector pack",
        }
    }

    fn effects(&self) -> Result<PackWriteEffects, String> {
        pack_effects(&self.plan, &self.plan.context)
    }

    fn apply(
        &self,
        write: &PackOwnerWrite<'_>,
        staged: &PackWriteStaged,
    ) -> Result<PackImportResult, String> {
        let replaced = super::undecodable::replace_undecodable_rows(
            write,
            &self.plan.record.tenant_id,
            self.plan.record.connector.as_str(),
        )?;
        let mut receipt = import_receipt(&self.plan, staged)?;
        super::undecodable::record_replacement(&mut receipt, replaced)?;
        apply_pack_rows(write, &self.plan, &receipt)?;
        Ok(PackImportResult::Imported {
            receipt: Box::new(receipt),
        })
    }
}

fn validate_plan(store: &AgentLibraryStore, plan: &ConnectorPackCommitPlan) -> Result<(), String> {
    validate_context(store, &plan.context)?;
    let expected_binding_revision = store.connector_pack_next_import_revision(
        &plan.record.tenant_id,
        &plan.record.connector,
        plan.expected_head
            .as_ref()
            .map(|head| head.binding_revision),
    )?;
    if plan.context.tenant_id != plan.record.tenant_id
        || plan.record.binding_revision != expected_binding_revision
        || plan.record.previous_pack_digest
            != plan.expected_head.as_ref().map(|head| head.pack_digest)
    {
        return Err(
            "CORRUPT_CONNECTOR_PACK: connector pack commit plan identity is inconsistent"
                .to_string(),
        );
    }
    for component in &plan.components {
        component.entry.validate()?;
        if component.entry.tenant_id != plan.context.tenant_id {
            return Err(
                "CORRUPT_CONNECTOR_PACK: connector pack component tenant differs from its import"
                    .to_string(),
            );
        }
    }
    for template in &plan.templates {
        template.entry.validate()?;
        let of_the_pack = matches!(
            &template.entry.origin,
            TemplateOrigin::PackPrompt { connector, .. }
                if connector == plan.record.connector.as_str()
        );
        if template.entry.tenant_id != plan.context.tenant_id || !of_the_pack {
            return Err(
                "CORRUPT_CONNECTOR_PACK: agent template does not belong to its import".to_string(),
            );
        }
    }
    if plan.record.committed_at_ms != plan.context.created_at_ms
        || plan
            .members
            .iter()
            .any(|member| member.last_record_id != plan.record.record_id)
    {
        return Err(
            "CORRUPT_CONNECTOR_PACK: connector pack commit plan provenance is inconsistent"
                .to_string(),
        );
    }
    let member_uris: std::collections::BTreeSet<&str> = plan
        .members
        .iter()
        .map(|member| member.uri.as_str())
        .collect();
    if member_uris.len() != plan.members.len() {
        return Err(
            "CORRUPT_CONNECTOR_PACK: connector pack commit plan contains duplicate member URIs"
                .to_string(),
        );
    }
    let mut holders: BTreeMap<(&str, u64), Vec<&ConnectorPackHolderCommit>> = BTreeMap::new();
    for holder in &plan.holders {
        let revision = (holder.component_id.as_str(), holder.entry_revision);
        holders.entry(revision).or_default().push(holder);
    }
    for component in &plan.components {
        let revision = (
            component.entry.component_id.as_str(),
            component.entry.entry_revision,
        );
        let body = component
            .entry
            .content_ref
            .as_deref()
            .and_then(|reference| reference.strip_prefix("eg-body:sha256:"))
            .ok_or_else(|| {
                "CORRUPT_CONNECTOR_PACK: connector pack component has no engine body reference"
                    .to_string()
            })?;
        let matching_holders = matching_body_holders(
            holders.get(&revision).into_iter().flatten().copied(),
            &component.entry.component_id,
            component.entry.entry_revision,
            body,
        );
        if matching_holders != 1 {
            return Err(
                "CORRUPT_CONNECTOR_PACK: connector pack component must have exactly one matching body holder".to_string(),
            );
        }
    }
    Ok(())
}

/// The body holders that pin one component revision's engine body
/// (MEDULLA-TYPED-PACKS-R023.2).
///
/// The holder's recorded length is the stored engine body's length, bounded by the
/// pack's own body bound and not by the agent-component content-read bound: a
/// chunked section joins into one body past the per-chunk bound, and the engine
/// body store admits such a body up to the archive total
/// (`MAX_PACK_ARCHIVE_BYTES`) — the bound the holder row's length came from. The
/// read-side bound stays what it is; this filter answers the pack question.
fn matching_body_holders<'a>(
    holders: impl IntoIterator<Item = &'a ConnectorPackHolderCommit>,
    component_id: &str,
    entry_revision: u64,
    body: &str,
) -> usize {
    holders
        .into_iter()
        .filter(|holder| {
            holder.component_id == component_id
                && holder.entry_revision == entry_revision
                && holder.body_sha256.to_hex() == body
                && holder.row.length <= MAX_PACK_ARCHIVE_BYTES
        })
        .count()
}

fn pack_effects(
    plan: &ConnectorPackCommitPlan,
    context: &medulla_agent_types::agent_library::AgentLibraryMutationContext,
) -> Result<PackWriteEffects, String> {
    let PackWriteEffects {
        mut operations,
        mut outbox,
    } = component_effects(&plan.components, &plan.templates, context)?;
    operations.push(MutationOperation {
        ordinal: 0,
        surface: MutationSurface::Lifecycle,
        domain: DurabilityDomain::ControlPlane,
        method: Method::ApplyMutation {
            event_type: "connector_pack_import".to_string(),
            query: plan.record.pack_digest.to_hex(),
            idempotency_key: None,
        },
    });
    renumber(&mut operations)?;
    outbox.push(import_event(&plan.record)?);
    Ok(PackWriteEffects { operations, outbox })
}

/// The event that has the projection worker bring the current head of this import's connector up
/// to date.
pub(super) fn import_event(record: &PackImportRecord) -> Result<MutationOutboxIntent, String> {
    let payload =
        medulla_storage_recovery::codec::encode_bounded(record, "connector pack import record")?;
    Ok(MutationOutboxIntent {
        topic: CONNECTOR_PACK_IMPORT_TOPIC.to_string(),
        key: format!(
            "{}:{}:{}",
            record.tenant_id,
            record.connector.as_str(),
            record.binding_revision
        ),
        payload,
        headers: BTreeMap::from([
            ("tenant_id".to_string(), record.tenant_id.clone()),
            (
                "connector".to_string(),
                record.connector.as_str().to_string(),
            ),
            ("record_id".to_string(), record.record_id.clone()),
            (
                "binding_revision".to_string(),
                record.binding_revision.to_string(),
            ),
        ]),
    })
}

/// The component revisions a pack write commits: for each page of them one operation and one
/// `medulla.agent-component.revision.v1` event that names them. Their number is not bounded.
pub(super) fn component_effects(
    components: &[ConnectorPackComponentCommit],
    templates: &[ConnectorPackTemplateCommit],
    context: &medulla_agent_types::agent_library::AgentLibraryMutationContext,
) -> Result<PackWriteEffects, String> {
    let mut operations = Vec::new();
    let mut outbox = Vec::new();
    let revisions = components.iter().map(|one| (one.kind, &one.entry));
    for page in revision_pages(revisions, context)? {
        operations.push(page_operation("agent_component_page", page.digest));
        outbox.push(page.intent);
    }
    // A template has no event of its own: the event of the pack's catalog covers it.
    for page in templates.chunks(MAX_EVENT_REVISIONS) {
        let mut fields = Vec::with_capacity(page.len() * 3);
        for one in page {
            let verb = TemplateLayer::verb(one.kind).as_str();
            fields.push(verb.as_bytes().to_vec());
            fields.push(one.entry.entry_revision.to_be_bytes().to_vec());
            fields.push(one.entry.definition_digest.as_bytes().to_vec());
        }
        let fields: Vec<&[u8]> = fields.iter().map(Vec::as_slice).collect();
        let digest = Digest256::framed(b"medulla/agent-template-page/v1", &fields)?;
        operations.push(page_operation("agent_template_page", digest.to_hex()));
    }
    renumber(&mut operations)?;
    Ok(PackWriteEffects { operations, outbox })
}

fn page_operation(event_type: &str, digest: String) -> MutationOperation {
    MutationOperation {
        ordinal: 0,
        surface: MutationSurface::Lifecycle,
        domain: DurabilityDomain::ControlPlane,
        method: Method::ApplyMutation {
            event_type: event_type.to_string(),
            query: digest,
            idempotency_key: None,
        },
    }
}

/// Give every operation its batch ordinal.
pub(super) fn renumber(operations: &mut [MutationOperation]) -> Result<(), String> {
    for (ordinal, operation) in operations.iter_mut().enumerate() {
        operation.ordinal = u32::try_from(ordinal)
            .map_err(|_| "connector pack operation count exceeds resource limits")?;
    }
    Ok(())
}

fn import_receipt(
    plan: &ConnectorPackCommitPlan,
    staged: &PackWriteStaged,
) -> Result<PackImportReceipt, String> {
    let mut counts = PackDispositionCounts::default();
    for entry in plan.record.all_entries() {
        match entry.disposition {
            PackDisposition::Published => counts.published += 1,
            PackDisposition::Revised => counts.revised += 1,
            PackDisposition::Unchanged => counts.unchanged += 1,
            PackDisposition::Withdrawn => counts.withdrawn += 1,
            PackDisposition::Republished => counts.republished += 1,
        }
    }
    Ok(PackImportReceipt {
        schema_version: plan.record.schema_version,
        tenant_id: plan.record.tenant_id.clone(),
        connector: plan.record.connector.clone(),
        binding_revision: plan.record.binding_revision,
        pack_digest: plan.record.pack_digest,
        content_digest: plan.record.content_digest,
        catalog: plan.record.catalog.clone(),
        previous_pack_digest: plan.record.previous_pack_digest,
        record_id: plan.record.record_id.clone(),
        batch_id: staged.batch_id.clone(),
        committed_version: staged.committed_version,
        counts,
        warnings: plan.record.warnings.clone(),
        proof_justifications: plan.proof_justifications.clone(),
        projection: plan.record.projection.clone(),
        object_model_shape_digest: plan.record.object_model_shape_digest,
        seed: plan.record.seed.clone(),
        release: plan.release_evidence.clone(),
        conformance: plan.conformance.clone(),
    })
}

fn apply_pack_rows(
    write: &PackOwnerWrite<'_>,
    plan: &ConnectorPackCommitPlan,
    receipt: &PackImportReceipt,
) -> Result<(), String> {
    let prior = compare_head(write, plan)?;
    if prior.is_none() {
        let (tenant, connector) = (&plan.record.tenant_id, &plan.record.connector);
        super::admin::refuse_look_alike(write, tenant, connector.as_str())?;
    }
    super::pins::resolve_pack_pins_in_write(
        write,
        &plan.context.tenant_id,
        &plan.components,
        &plan.templates,
    )?;
    apply_catalog_rows(
        write,
        &PackCatalogRows {
            context: &plan.context,
            connector: plan.record.connector.as_str(),
            components: &plan.components,
            templates: &plan.templates,
            members: &plan.members,
            holders: &plan.holders,
        },
    )?;
    apply_import_record(write, plan)?;
    apply_head(write, plan, receipt, prior)
}

/// The catalog rows one pack write names: component revisions, member rows
/// and the body holders that keep each written revision's body alive.
pub(super) struct PackCatalogRows<'a> {
    pub(super) context: &'a medulla_agent_types::agent_library::AgentLibraryMutationContext,
    pub(super) connector: &'a str,
    pub(super) components: &'a [ConnectorPackComponentCommit],
    pub(super) templates: &'a [ConnectorPackTemplateCommit],
    pub(super) members: &'a [ConnectorPackMemberRow],
    pub(super) holders: &'a [ConnectorPackHolderCommit],
}

/// Write component revisions (each under its own revision CAS), member rows
/// and body holders. A holder that already exists must be byte-identical:
/// holders are retained history, never rewritten.
pub(super) fn apply_catalog_rows(
    write: &PackOwnerWrite<'_>,
    rows: &PackCatalogRows<'_>,
) -> Result<(), String> {
    for component in rows.components {
        let bytes = medulla_storage_recovery::codec::encode_bounded(
            &component.entry,
            "agent component revision",
        )?;
        apply_revision_rows::<ComponentLayer>(
            write,
            component_tables(),
            rows.context,
            component.expected_revision,
            &component.entry,
            &bytes,
        )?;
    }
    for template in rows.templates {
        let bytes = medulla_storage_recovery::codec::encode_bounded(
            &template.entry,
            "agent template revision",
        )?;
        apply_revision_rows::<TemplateLayer>(
            write,
            template_tables(),
            rows.context,
            template.expected_revision,
            &template.entry,
            &bytes,
        )?;
    }
    let tenant = rows.context.tenant_id.as_str();
    let mut members = write.open_table(medulla_storage::CONNECTOR_PACK_MEMBERS)?;
    for member in rows.members {
        let bytes =
            medulla_storage_recovery::codec::encode_bounded(member, "connector pack member")?;
        members
            .insert(
                (tenant, rows.connector, member.uri.as_str()),
                bytes.as_slice(),
            )
            .map_err(|error| error.to_string())?;
    }
    apply_holders(write, tenant, rows.holders)
}

fn apply_import_record(
    write: &PackOwnerWrite<'_>,
    plan: &ConnectorPackCommitPlan,
) -> Result<(), String> {
    let tenant = plan.record.tenant_id.as_str();
    let connector = plan.record.connector.as_str();
    let mut imports = write.open_table(medulla_storage::CONNECTOR_PACK_IMPORTS)?;
    let record_bytes = medulla_storage_recovery::codec::encode_bounded(
        &plan.record,
        "connector pack import record",
    )?;
    if imports
        .get((tenant, connector, plan.record.binding_revision))
        .map_err(|error| error.to_string())?
        .is_some()
    {
        return Err("connector pack import revision already exists".to_string());
    }
    imports
        .insert(
            (tenant, connector, plan.record.binding_revision),
            record_bytes.as_slice(),
        )
        .map_err(|error| error.to_string())?;
    Ok(())
}

fn apply_head(
    write: &PackOwnerWrite<'_>,
    plan: &ConnectorPackCommitPlan,
    receipt: &PackImportReceipt,
    prior: Option<ConnectorPackHeadRow>,
) -> Result<(), String> {
    let mut prior = prior;
    if let Some(row) = prior.as_mut() {
        let next = plan.release.as_ref();
        let next = next.map_or("", |release| release.version.version.as_str());
        let approved = plan.release_evidence.as_ref();
        let approved = approved.and_then(|evidence| evidence.change_request.as_ref());
        let held = row.pending_release.as_ref().map(|held| held.view());
        let activated = held.is_some_and(|held| approved == Some(&held.change_request));
        row.end_held_release(if activated {
            HoldEnd::Activated
        } else {
            HoldEnd::SupersededBy(next)
        })?;
    }
    let (visible_record_id, catalog, ended_releases) = prior
        .map(|row| (row.head.visible_record_id, row.catalog, row.ended_releases))
        .unwrap_or_default();
    let catalog = catalog.map(|state| state.replace_pack()).transpose();
    let catalog = catalog.map_err(|refused| refused.to_string())?;
    let tenant = plan.record.tenant_id.as_str();
    let connector = plan.record.connector.as_str();
    let head = ConnectorPackHeadRow {
        head: PackHeadView {
            binding_revision: plan.record.binding_revision,
            pack_digest: plan.record.pack_digest,
            content_digest: plan.record.content_digest,
            catalog: plan.record.catalog.clone(),
            server_contract_version: plan.record.server.contract_version.clone(),
            server_package_version: plan.record.server.package_version.clone(),
            record_id: plan.record.record_id.clone(),
            // The prior GraphSchema source remains served until this head's
            // projection completes its exact-head visibility CAS. A pack with
            // nothing to project is visible the moment it commits.
            visible_record_id: match plan.record.projection {
                PackProjectionState::None => Some(plan.record.record_id.clone()),
                PackProjectionState::Pending
                | PackProjectionState::Applied { .. }
                | PackProjectionState::Failed { .. } => visible_record_id,
            },
            committed_at_ms: plan.record.committed_at_ms,
        },
        receipt: receipt.clone(),
        projection_retry: None,
        pending_release: None,
        ended_releases,
        catalog,
    };
    let bytes = medulla_storage_recovery::codec::encode_bounded(&head, "connector pack head")?;
    write
        .open_table(medulla_storage::CONNECTOR_PACK_HEADS)?
        .insert((tenant, connector), bytes.as_slice())
        .map_err(|error| error.to_string())?;
    let release = ConnectorPackReleaseRow {
        binding_revision: plan.record.binding_revision,
        release: plan.release.clone(),
        conformance_evidence: issue_conformance_evidence(plan),
    };
    super::release::write_release_row(write, tenant, connector, &release)
}

/// The evidence the import issues: one fingerprint per tool the committed pack serves (a
/// withdrawn tool is not served), at the import's commit time.
fn issue_conformance_evidence(
    plan: &ConnectorPackCommitPlan,
) -> medulla_catalog_types::connector_pack::conformance_evidence::ConformanceEvidence {
    let tool_fingerprints = plan
        .record
        .all_entries()
        .filter(|entry| {
            entry.kind == medulla_catalog_types::connector_pack::PackEntryKind::Tool
                && entry.disposition
                    != medulla_catalog_types::connector_pack::PackDisposition::Withdrawn
        })
        .map(|entry| (entry.uri.clone(), entry.entry_digest))
        .collect();
    medulla_catalog_types::connector_pack::conformance_evidence::ConformanceEvidence::issue(
        plan.record.tenant_id.clone(),
        plan.record.connector.clone(),
        plan.record.binding_revision,
        plan.record.pack_digest,
        tool_fingerprints,
        plan.record.committed_at_ms,
        plan.evidence_ttl_ms,
    )
}

fn compare_head(
    write: &PackOwnerWrite<'_>,
    plan: &ConnectorPackCommitPlan,
) -> Result<Option<ConnectorPackHeadRow>, String> {
    let heads = write.open_table(medulla_storage::CONNECTOR_PACK_HEADS)?;
    let actual = heads
        .get((
            plan.record.tenant_id.as_str(),
            plan.record.connector.as_str(),
        ))
        .map_err(|error| error.to_string())?
        // An undecodable head is replaced by this import (R041.2), so it
        // compares as absent.
        .and_then(|value| {
            medulla_persistence_records::agent_row::try_decode_pack::<ConnectorPackHeadRow>(
                value.value(),
            )
            .ok()
        });
    let actual_head = actual.as_ref().map(|row| PackHeadRef {
        binding_revision: row.head.binding_revision,
        pack_digest: row.head.pack_digest,
    });
    if actual_head != plan.expected_head {
        return Err("PACK_HEAD_CONFLICT: connector pack head changed".to_string());
    }
    Ok(actual)
}

#[cfg(test)]
mod tests {
    use super::matching_body_holders;
    use medulla_persistence_records::connector_pack_rows::{
        ConnectorPackBodyHolderRow, ConnectorPackHolderCommit,
    };
    use medulla_types_contract::contract::Digest256;

    // spec: MEDULLA-TYPED-PACKS-R023.2
    #[test]
    fn a_joined_chunked_section_holder_past_two_mib_is_the_one_matching_holder() {
        let digest = Digest256::from_bytes([7; 32]);
        let body = digest.to_hex();
        let holder = |length: u64| ConnectorPackHolderCommit {
            body_sha256: digest,
            component_id: "component:ontology-large".to_string(),
            entry_revision: 1,
            row: ConnectorPackBodyHolderRow {
                engine_manifest_digest: "manifest-digest".to_string(),
                length,
            },
        };
        // The agent-component read bound (2 MiB) is not the pack body bound: the
        // served section of tests/test_connector_pack_paged.py is 2.5 MiB, one
        // joined body past the per-chunk bound and under the archive total.
        let joined = 2 * 1024 * 1024 + 512 * 1024;
        assert_eq!(
            matching_body_holders(&[holder(joined)], "component:ontology-large", 1, &body),
            1
        );
        // The bound stays real: a holder past the archive total matches nothing.
        assert_eq!(
            matching_body_holders(
                &[holder(super::MAX_PACK_ARCHIVE_BYTES + 1)],
                "component:ontology-large",
                1,
                &body
            ),
            0
        );
        // The other criteria still bind: a different revision matches nothing.
        assert_eq!(
            matching_body_holders(&[holder(joined)], "component:ontology-large", 2, &body),
            0
        );
    }
}
