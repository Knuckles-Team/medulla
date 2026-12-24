//! Durable ConnectorPack schema-projection preparation and completion.
//!
//! Preparation resolves the exact current head, retained import record, and
//! engine-owned schema body holders from one Agent Library snapshot. Completion
//! changes the retained record, receipt, and visibility pointer in one admitted
//! owner transaction guarded by an exact-head CAS.

use medulla_agent_types::{
    agent_library::AgentLibraryLifecycle, agent_library::AgentLibraryMutationContext,
};
use medulla_catalog_types::{
    connector_pack::McpCatalogSnapshotBinding, connector_pack::PackHeadRef,
    connector_pack::PackImportReceipt, connector_pack::PackImportRecord,
    connector_pack::PackImportResult, connector_pack::PackProjectionState,
    connector_pack::CONNECTOR_PACK_RESULT_SCHEMA_ID,
};
use medulla_mutation_types::mutation_scope::DurabilityDomain;
use medulla_mutation_types::mutation_scope::MutationOutboxIntent;
use medulla_mutation_types::mutation_scope::MutationSurface;
use medulla_protocol_types::mutation_batch::MutationOperation;
use medulla_protocol_types::protocol::Method;
use medulla_types_contract::contract::{Digest256, ResourceId};
use medulla_types_contract::transition_refused::MachineState;
use redb::ReadableTable;

use super::{ConnectorPackBodyHolderRow, ConnectorPackHeadRow, ConnectorPackMemberRow};
use medulla_persistence_records::agent_library::AgentLibraryStore;
use medulla_persistence_records::connector_pack_rows::admitted::{
    PackOwnerWrite, PackWriteEffects, PackWriteIdentity, PackWriteJob, PackWriteStaged,
};

/// One semantic body of the pack head a projection reads from blob storage.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PackProjectionBody {
    /// The member's resource URI inside the pack.
    pub uri: String,
    /// What kind of pack entry the member is.
    pub kind: medulla_catalog_types::connector_pack::PackEntryKind,
    /// The digest of the body in blob storage.
    pub body_sha256: Digest256,
    /// The engine-owned storage manifest that holds the body.
    pub engine_manifest_digest: String,
    /// The body's length in bytes.
    pub length: u64,
}

/// One tool, prompt, skill or server member of the pack head, as the surface
/// projection reads it (MEDULLA-TYPED-PACKS-R102.2). A withdrawn member stays
/// listed so its node keeps `cp:lifecycle "withdrawn"`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PackSurfaceMember {
    /// The member's resource URI inside the pack.
    pub uri: String,
    /// What kind of pack entry the member is.
    pub kind: medulla_catalog_types::connector_pack::PackEntryKind,
    /// The Agent Component the member was published as.
    pub component_id: String,
    /// The component revision the member names.
    pub entry_revision: u64,
    /// The member's lifecycle in the Agent Library.
    pub lifecycle: AgentLibraryLifecycle,
}

impl PackSurfaceMember {
    /// The member of a surface kind, or `None` for a schema or file member.
    fn of(member: &ConnectorPackMemberRow) -> Option<Self> {
        use medulla_catalog_types::connector_pack::PackEntryKind as Kind;
        matches!(
            member.kind,
            Kind::McpServer | Kind::Tool | Kind::Prompt | Kind::Skill
        )
        .then(|| Self {
            uri: member.uri.clone(),
            kind: member.kind,
            component_id: member.component_id.clone(),
            entry_revision: member.entry_revision,
            lifecycle: member.lifecycle,
        })
    }
}

/// What one projection of a connector's committed pack head applies, read from
/// one Agent Library snapshot.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConnectorPackProjectionPlan {
    /// The tenant the pack belongs to.
    pub tenant_id: String,
    /// The connector whose pack is projected.
    pub connector: ResourceId,
    pub(crate) head: PackHeadRef,
    pub(crate) catalog: McpCatalogSnapshotBinding,
    /// The import record of the head the plan projects.
    pub record_id: String,
    /// The principal that imported the pack, named on the import record (the
    /// Connector-pack row of the classification table): the originator the
    /// projection commits as (MEDULLA-PLACEMENT-R790.3).
    pub importer: String,
    /// The semantic bodies of the head, read and verified from blob storage.
    pub bodies: Vec<PackProjectionBody>,
    /// Held declarations pinned to the current tenant/head, never executable bindings.
    pub source_registrations: Vec<medulla_catalog_types::connector_pack::PackSourceRegistration>,
    /// The surface members of the head, sorted by URI.
    pub surface: Vec<PackSurfaceMember>,
    /// The seed import receipt of the head's import record, absent when the pack carries no
    /// seed parts (MEDULLA-TYPED-PACKS-R104.5). The projection writes it as receipt nodes.
    pub seed: Option<medulla_catalog_types::connector_pack::SeedImportReceipt>,
}

impl ConnectorPackProjectionPlan {
    /// The pack digest of the head this plan projects.
    pub fn pack_digest(&self) -> &Digest256 {
        &self.head.pack_digest
    }
}

/// Preparation and commit of a connector pack's graph projection, over the Agent Library store.
pub trait ConnectorPackProjectionExt {
    /// Read the current committed head of `connector` with its import record,
    /// members and body holders from one snapshot: the plan a projection applies.
    fn prepare_connector_pack_projection(
        &self,
        tenant_id: &str,
        connector: &ResourceId,
    ) -> Result<ConnectorPackProjectionPlan, String>;

    /// Complete the projection of `plan` with its outcome, without a surface
    /// outbox row.
    fn commit_connector_pack_projection(
        &self,
        context: AgentLibraryMutationContext,
        plan: &ConnectorPackProjectionPlan,
        projection: PackProjectionState,
    ) -> Result<PackImportReceipt, String>;

    /// Complete the projection and, for an applied one, leave the surface
    /// outbox row the capability feed consumes in the same commit
    /// (MEDULLA-DECISION-ENGINE-R172.12.3). `surface` is the declared surface
    /// links of the head's members; a failed projection publishes nothing.
    fn commit_connector_pack_projection_with_surface(
        &self,
        context: AgentLibraryMutationContext,
        plan: &ConnectorPackProjectionPlan,
        projection: PackProjectionState,
        surface: Option<Vec<medulla_catalog_types::connector_pack::PackSurfaceFacts>>,
    ) -> Result<PackImportReceipt, String>;
}

impl ConnectorPackProjectionExt for AgentLibraryStore {
    fn prepare_connector_pack_projection(
        &self,
        tenant_id: &str,
        connector: &ResourceId,
    ) -> Result<ConnectorPackProjectionPlan, String> {
        medulla_agent_types::agent_library::validate_key(tenant_id, connector.as_str())?;
        let read = self.read()?;
        let heads = read.open_owner_table(medulla_storage::CONNECTOR_PACK_HEADS)?;
        let imports = read.open_owner_table(medulla_storage::CONNECTOR_PACK_IMPORTS)?;
        let members = read.open_owner_table(medulla_storage::CONNECTOR_PACK_MEMBERS)?;
        let holders = read.open_owner_table(medulla_storage::CONNECTOR_PACK_BODY_HOLDERS)?;
        let head = heads
            .get((tenant_id, connector.as_str()))
            .map_err(|error| error.to_string())?
            .ok_or_else(|| {
                "PACK_PROJECTION_NO_HEAD: connector has no committed pack".to_string()
            })?;
        let head: ConnectorPackHeadRow =
            medulla_persistence_records::connector_pack_rows::decode_stored(
                head.value(),
                "connector pack head",
            )?;
        let record = imports
            .get((tenant_id, connector.as_str(), head.head.binding_revision))
            .map_err(|error| error.to_string())?
            .ok_or_else(|| {
                "CORRUPT_CONNECTOR_PACK: head has no retained import record".to_string()
            })?;
        let record: PackImportRecord =
            medulla_persistence_records::connector_pack_rows::decode_stored(
                record.value(),
                "connector pack import record",
            )?;
        validate_head_record(tenant_id, connector, &head, &record)?;

        let mut bodies = Vec::new();
        let mut source_registrations = Vec::new();
        let mut surface = Vec::new();
        for row in members
            .range((tenant_id, connector.as_str(), "")..)
            .map_err(|error| error.to_string())?
        {
            let (key, value) = row.map_err(|error| error.to_string())?;
            let (row_tenant, row_connector, _) = key.value();
            if row_tenant != tenant_id || row_connector != connector.as_str() {
                break;
            }
            let member: ConnectorPackMemberRow =
                medulla_persistence_records::connector_pack_rows::decode_stored(
                    value.value(),
                    "connector pack member",
                )?;
            surface.extend(PackSurfaceMember::of(&member));
            // The connector declaration is projected too: its contract maps to
            // `cp:` triples in the pack graph (MEDULLA-CQ-CONN-R084.4).
            let declaration = member.kind
                == medulla_catalog_types::connector_pack::PackEntryKind::Resource
                && member.uri == super::CONNECTOR_DECLARATION_URI;
            if !(declaration
                || matches!(
                    member.kind,
                    medulla_catalog_types::connector_pack::PackEntryKind::Ontology
                        | medulla_catalog_types::connector_pack::PackEntryKind::Shapes
                        | medulla_catalog_types::connector_pack::PackEntryKind::Crosswalk
                        | medulla_catalog_types::connector_pack::PackEntryKind::SeedPart
                        | medulla_catalog_types::connector_pack::PackEntryKind::ExternalSchema
                ))
                || member.lifecycle != AgentLibraryLifecycle::Published
            {
                continue;
            }
            if member.last_record_id != record.record_id {
                return Err(
                    "CORRUPT_CONNECTOR_PACK: schema member is not from the current head".into(),
                );
            }
            let body_hex = member.body_sha256.to_hex();
            let holder = holders
                .get((
                    tenant_id,
                    body_hex.as_str(),
                    member.component_id.as_str(),
                    member.entry_revision,
                ))
                .map_err(|error| error.to_string())?
                .ok_or_else(|| {
                    format!(
                        "BODY_MISSING: schema member '{}' has no engine body holder",
                        member.uri
                    )
                })?;
            let holder: ConnectorPackBodyHolderRow =
                medulla_persistence_records::connector_pack_rows::decode_stored(
                    holder.value(),
                    "connector pack body holder",
                )?;
            if holder.engine_manifest_digest != member.engine_manifest_digest
                || holder.length != member.body_length
            {
                return Err(
                    "BODY_MISSING: schema member body holder differs from its catalog row".into(),
                );
            }
            for source in member.source_registrations.iter().filter(|_| !declaration) {
                if source.connector != *connector || source.resource_uri != member.uri {
                    return Err(
                        "CORRUPT_CONNECTOR_PACK: source registration differs from its member"
                            .into(),
                    );
                }
                source_registrations.push(source.clone());
            }
            bodies.push(PackProjectionBody {
                uri: member.uri,
                kind: member.kind,
                body_sha256: member.body_sha256,
                engine_manifest_digest: holder.engine_manifest_digest,
                length: holder.length,
            });
        }
        bodies.sort_by(|left, right| left.uri.cmp(&right.uri));
        surface.sort_by(|left, right| left.uri.cmp(&right.uri));
        Ok(ConnectorPackProjectionPlan {
            tenant_id: tenant_id.to_string(),
            connector: connector.clone(),
            head: PackHeadRef {
                binding_revision: head.head.binding_revision,
                pack_digest: head.head.pack_digest,
            },
            catalog: head.head.catalog,
            record_id: head.head.record_id,
            importer: record.importer.clone(),
            bodies,
            source_registrations,
            surface,
            seed: record.seed.clone(),
        })
    }

    fn commit_connector_pack_projection(
        &self,
        context: AgentLibraryMutationContext,
        plan: &ConnectorPackProjectionPlan,
        projection: PackProjectionState,
    ) -> Result<PackImportReceipt, String> {
        self.commit_connector_pack_projection_with_surface(context, plan, projection, None)
    }

    fn commit_connector_pack_projection_with_surface(
        &self,
        context: AgentLibraryMutationContext,
        plan: &ConnectorPackProjectionPlan,
        projection: PackProjectionState,
        surface: Option<Vec<medulla_catalog_types::connector_pack::PackSurfaceFacts>>,
    ) -> Result<PackImportReceipt, String> {
        validate_projection_identity(&context, plan, &projection)?;
        let outbox = match (&projection, surface) {
            (PackProjectionState::Applied { .. }, Some(members)) => {
                vec![surface_intent(plan, members)?]
            }
            _ => Vec::new(),
        };
        // Projections that end at the same time share a durable commit with each other and with
        // the imports that wait for one; each keeps its own identity, ledger row and answer.
        let result = self.commit_joined_import(Box::new(ProjectionWrite {
            context,
            plan: plan.clone(),
            projection,
            outbox,
        }))?;
        match result {
            PackImportResult::Imported { receipt } => Ok(*receipt),
            PackImportResult::Unchanged { .. } | PackImportResult::Rejected { .. } => {
                Err("CORRUPT_MUTATION_LEDGER: projection replay is not imported".into())
            }
        }
    }
}

/// The end of one projection as the library commits it, by itself or with other pack writes.
struct ProjectionWrite {
    context: AgentLibraryMutationContext,
    plan: ConnectorPackProjectionPlan,
    projection: PackProjectionState,
    outbox: Vec<MutationOutboxIntent>,
}

impl PackWriteJob<PackImportResult> for ProjectionWrite {
    fn context(&self) -> &AgentLibraryMutationContext {
        &self.context
    }

    fn identity(&self) -> PackWriteIdentity<'_> {
        PackWriteIdentity {
            purpose: "connector-pack:reproject",
            kind: "connector-pack-reproject",
            slug: "connector-pack-projection",
            subject: self.plan.connector.as_str(),
            revision: self.plan.head.binding_revision,
            discriminator: Some(&self.plan.record_id),
            result_schema: CONNECTOR_PACK_RESULT_SCHEMA_ID,
            noun: "connector pack projection",
        }
    }

    fn effects(&self) -> Result<PackWriteEffects, String> {
        Ok(PackWriteEffects {
            operations: projection_operations(&self.plan, &self.projection),
            outbox: self.outbox.clone(),
        })
    }

    fn apply(
        &self,
        write: &PackOwnerWrite<'_>,
        _staged: &PackWriteStaged,
    ) -> Result<PackImportResult, String> {
        let receipt = apply_projection_rows(write, &self.plan, self.projection.clone())?;
        Ok(PackImportResult::Imported {
            receipt: Box::new(receipt),
        })
    }
}

/// The surface outbox row of an applied projection.
fn surface_intent(
    plan: &ConnectorPackProjectionPlan,
    members: Vec<medulla_catalog_types::connector_pack::PackSurfaceFacts>,
) -> Result<MutationOutboxIntent, String> {
    let event = medulla_catalog_types::connector_pack::PackSurfaceEvent {
        tenant_id: plan.tenant_id.clone(),
        connector: plan.connector.as_str().to_string(),
        binding_revision: plan.head.binding_revision,
        pack_digest: plan.pack_digest().to_hex(),
        members,
    };
    Ok(
        medulla_mutation_types::mutation_scope::MutationOutboxIntent {
            topic: medulla_catalog_types::connector_pack::CONNECTOR_PACK_SURFACE_TOPIC.to_string(),
            key: format!(
                "{}:{}:{}",
                event.tenant_id, event.connector, event.binding_revision
            ),
            payload: medulla_storage_recovery::codec::encode_bounded(
                &event,
                "connector pack surface event",
            )?,
            headers: std::collections::BTreeMap::from([
                ("tenant_id".to_string(), event.tenant_id.clone()),
                ("connector".to_string(), event.connector.clone()),
                (
                    "binding_revision".to_string(),
                    event.binding_revision.to_string(),
                ),
            ]),
        },
    )
}

fn validate_head_record(
    tenant_id: &str,
    connector: &ResourceId,
    head: &ConnectorPackHeadRow,
    record: &PackImportRecord,
) -> Result<(), String> {
    if !record_matches_head(tenant_id, connector, head, record)
        || !receipt_matches_record(tenant_id, connector, head, record)
    {
        return Err("CORRUPT_CONNECTOR_PACK: head, record and receipt disagree".into());
    }
    Ok(())
}

fn record_matches_head(
    tenant_id: &str,
    connector: &ResourceId,
    head: &ConnectorPackHeadRow,
    record: &PackImportRecord,
) -> bool {
    record.tenant_id == tenant_id
        && record.connector == *connector
        && record.binding_revision == head.head.binding_revision
        && record.pack_digest == head.head.pack_digest
        && record.catalog == head.head.catalog
        && record.record_id == head.head.record_id
}

fn receipt_matches_record(
    tenant_id: &str,
    connector: &ResourceId,
    head: &ConnectorPackHeadRow,
    record: &PackImportRecord,
) -> bool {
    head.receipt.tenant_id == tenant_id
        && head.receipt.connector == *connector
        && head.receipt.binding_revision == record.binding_revision
        && head.receipt.pack_digest == record.pack_digest
        && head.receipt.catalog == record.catalog
        && head.receipt.record_id == record.record_id
}

/// The per-pack projection retry state on the pack head, over the Agent Library store.
pub trait ConnectorPackProjectionRetryExt {
    /// Record `retry` as the projection retry state of `plan`'s head
    /// (MEDULLA-TYPED-PACKS-R096.2). One write per attempt: the attempt is part of
    /// the replay identity, so a re-delivered attempt replays and a later one
    /// writes.
    fn record_connector_pack_projection_retry(
        &self,
        context: AgentLibraryMutationContext,
        plan: &ConnectorPackProjectionPlan,
        retry: &medulla_persistence_records::connector_pack_rows::projection_retry::PackProjectionRetry,
    ) -> Result<(), String>;

    /// The projection retry state of `connector`'s current head record, if any.
    fn connector_pack_projection_retry(
        &self,
        tenant_id: &str,
        connector: &ResourceId,
    ) -> Result<
        Option<
            medulla_persistence_records::connector_pack_rows::projection_retry::PackProjectionRetry,
        >,
        String,
    >;

    /// The connectors of `tenant_id` whose current head has a retry due at `now_ms`.
    fn due_connector_pack_retries(
        &self,
        tenant_id: &str,
        now_ms: u64,
    ) -> Result<Vec<ResourceId>, String>;
}

impl ConnectorPackProjectionRetryExt for AgentLibraryStore {
    fn record_connector_pack_projection_retry(
        &self,
        context: AgentLibraryMutationContext,
        plan: &ConnectorPackProjectionPlan,
        retry: &medulla_persistence_records::connector_pack_rows::projection_retry::PackProjectionRetry,
    ) -> Result<(), String> {
        if context.tenant_id != plan.tenant_id || retry.record_id != plan.record_id {
            return Err("connector pack projection retry differs from its plan".into());
        }
        let discriminator = format!("{}#retry-{}", plan.record_id, retry.attempt);
        let identity = PackWriteIdentity {
            purpose: "connector-pack:reproject",
            kind: "connector-pack-projection-retry",
            slug: "connector-pack-projection",
            subject: plan.connector.as_str(),
            revision: plan.head.binding_revision,
            discriminator: Some(&discriminator),
            result_schema: CONNECTOR_PACK_RESULT_SCHEMA_ID,
            noun: "connector pack projection retry",
        };
        let effects = PackWriteEffects {
            operations: vec![MutationOperation {
                ordinal: 0,
                surface: MutationSurface::Lifecycle,
                domain: DurabilityDomain::ControlPlane,
                method: Method::ApplyMutation {
                    event_type: format!("connector_pack_projection_{}", retry.phase.stored()),
                    query: format!("{}:{}", discriminator, plan.head.pack_digest),
                    idempotency_key: None,
                },
            }],
            outbox: Vec::new(),
        };
        let retry = retry.clone();
        let result = self.commit_pack_write(&context, identity, effects, |write, _| {
            let tenant = plan.tenant_id.as_str();
            let connector = plan.connector.as_str();
            let mut heads = write.open_table(medulla_storage::CONNECTOR_PACK_HEADS)?;
            let current = heads
                .get((tenant, connector))
                .map_err(|error| error.to_string())?
                .ok_or_else(|| "PACK_PLAN_STALE: connector pack head disappeared".to_string())?;
            let mut head: ConnectorPackHeadRow =
                medulla_persistence_records::connector_pack_rows::decode_stored(
                    current.value(),
                    "connector pack head",
                )?;
            drop(current);
            if head.head.record_id != plan.record_id {
                return Err("PACK_PLAN_STALE: connector pack head changed".into());
            }
            head.projection_retry = Some(retry);
            let bytes =
                medulla_storage_recovery::codec::encode_bounded(&head, "connector pack head")?;
            heads
                .insert((tenant, connector), bytes.as_slice())
                .map_err(|error| error.to_string())?;
            Ok(PackImportResult::Imported {
                receipt: Box::new(head.receipt),
            })
        })?;
        match result {
            PackImportResult::Imported { .. } => Ok(()),
            PackImportResult::Unchanged { .. } | PackImportResult::Rejected { .. } => {
                Err("CORRUPT_MUTATION_LEDGER: projection retry replay is not imported".into())
            }
        }
    }

    fn connector_pack_projection_retry(
        &self,
        tenant_id: &str,
        connector: &ResourceId,
    ) -> Result<
        Option<
            medulla_persistence_records::connector_pack_rows::projection_retry::PackProjectionRetry,
        >,
        String,
    > {
        medulla_agent_types::agent_library::validate_key(tenant_id, connector.as_str())?;
        let read = self.read()?;
        let heads = read.open_owner_table(medulla_storage::CONNECTOR_PACK_HEADS)?;
        let Some(row) = heads
            .get((tenant_id, connector.as_str()))
            .map_err(|error| error.to_string())?
        else {
            return Ok(None);
        };
        let head: ConnectorPackHeadRow =
            medulla_persistence_records::connector_pack_rows::decode_stored(
                row.value(),
                "connector pack head",
            )?;
        Ok(head
            .projection_retry
            .filter(|retry| retry.record_id == head.head.record_id))
    }

    fn due_connector_pack_retries(
        &self,
        tenant_id: &str,
        now_ms: u64,
    ) -> Result<Vec<ResourceId>, String> {
        let read = self.read()?;
        let heads = read.open_owner_table(medulla_storage::CONNECTOR_PACK_HEADS)?;
        let mut due = Vec::new();
        for (connector, head) in super::undecodable::tenant_heads(&heads, tenant_id)? {
            // A head that does not decode is replaced by an import, not projected again.
            let Ok(head) = head else {
                continue;
            };
            let Some(retry) = head.projection_retry.as_ref() else {
                continue;
            };
            if retry.record_id == head.head.record_id
                && !retry.is_terminal()
                && retry.next_attempt_ms <= now_ms
                // A visible head is due only for its catalog (MEDULLA-TYPED-PACKS-R106.8).
                && (head.catalog.is_some()
                    || head.head.visible_record_id.as_deref()
                        != Some(head.head.record_id.as_str()))
            {
                due.push(connector);
            }
        }
        Ok(due)
    }
}

fn validate_projection_identity(
    context: &AgentLibraryMutationContext,
    plan: &ConnectorPackProjectionPlan,
    projection: &PackProjectionState,
) -> Result<(), String> {
    if context.tenant_id != plan.tenant_id {
        return Err("connector pack projection tenant differs from its plan".into());
    }
    match projection {
        PackProjectionState::Applied {
            graph,
            graph_version,
        } if reserved_projection_graph(graph) && *graph_version > 0 => Ok(()),
        PackProjectionState::Failed { code, detail }
            if valid_projection_code(code)
                && detail.as_deref().is_none_or(valid_failure_detail) =>
        {
            Ok(())
        }
        PackProjectionState::Applied { .. } => {
            Err("connector pack projection graph identity is invalid".into())
        }
        PackProjectionState::Failed { .. } => {
            Err("connector pack projection failure code is invalid".into())
        }
        PackProjectionState::None | PackProjectionState::Pending => {
            Err("connector pack projection completion must be terminal".into())
        }
    }
}

fn valid_projection_code(code: &str) -> bool {
    !code.is_empty()
        && code.len() <= 256
        && code
            .bytes()
            .all(|byte| byte.is_ascii_uppercase() || byte.is_ascii_digit() || byte == b'_')
}

fn valid_failure_detail(detail: &str) -> bool {
    detail.len() <= medulla_catalog_types::connector_pack::MAX_PROJECTION_FAILURE_DETAIL_BYTES
        && !detail.chars().any(char::is_control)
}

fn reserved_projection_graph(graph: &str) -> bool {
    graph.strip_prefix("pack__").is_some_and(|digest| {
        digest.len() == 64
            && digest
                .bytes()
                .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
    })
}

fn projection_operations(
    plan: &ConnectorPackProjectionPlan,
    projection: &PackProjectionState,
) -> Vec<MutationOperation> {
    let state = match projection {
        PackProjectionState::Applied { .. } => "applied",
        PackProjectionState::Failed { .. } => "failed",
        PackProjectionState::None => "none",
        PackProjectionState::Pending => "pending",
    };
    vec![MutationOperation {
        ordinal: 0,
        surface: MutationSurface::Lifecycle,
        domain: DurabilityDomain::ControlPlane,
        method: Method::ApplyMutation {
            event_type: format!("connector_pack_projection_{state}"),
            query: format!("{}:{}", plan.record_id, plan.head.pack_digest),
            idempotency_key: None,
        },
    }]
}

fn apply_projection_rows(
    write: &PackOwnerWrite<'_>,
    plan: &ConnectorPackProjectionPlan,
    projection: PackProjectionState,
) -> Result<PackImportReceipt, String> {
    let tenant = plan.tenant_id.as_str();
    let connector = plan.connector.as_str();
    let mut heads = write.open_table(medulla_storage::CONNECTOR_PACK_HEADS)?;
    let current = heads
        .get((tenant, connector))
        .map_err(|error| error.to_string())?
        .ok_or_else(|| "PACK_PLAN_STALE: connector pack head disappeared".to_string())?;
    let mut head: ConnectorPackHeadRow =
        medulla_persistence_records::connector_pack_rows::decode_stored(
            current.value(),
            "connector pack head",
        )?;
    drop(current);
    if head.head.binding_revision != plan.head.binding_revision
        || head.head.pack_digest != plan.head.pack_digest
        || head.head.catalog != plan.catalog
        || head.head.record_id != plan.record_id
    {
        return Err("PACK_PLAN_STALE: connector pack head changed".into());
    }
    let mut imports = write.open_table(medulla_storage::CONNECTOR_PACK_IMPORTS)?;
    let current = imports
        .get((tenant, connector, plan.head.binding_revision))
        .map_err(|error| error.to_string())?
        .ok_or_else(|| "PACK_PLAN_STALE: connector pack record disappeared".to_string())?;
    let mut record: PackImportRecord =
        medulla_persistence_records::connector_pack_rows::decode_stored(
            current.value(),
            "connector pack import record",
        )?;
    drop(current);
    validate_head_record(tenant, &plan.connector, &head, &record)?;
    record.projection = projection.clone();
    head.receipt.projection = projection.clone();
    if matches!(projection, PackProjectionState::Applied { .. }) {
        head.head.visible_record_id = Some(plan.record_id.clone());
        head.projection_retry = None;
    }
    let record_bytes =
        medulla_storage_recovery::codec::encode_bounded(&record, "connector pack import record")?;
    imports
        .insert(
            (tenant, connector, plan.head.binding_revision),
            record_bytes.as_slice(),
        )
        .map_err(|error| error.to_string())?;
    let head_bytes = medulla_storage_recovery::codec::encode_bounded(&head, "connector pack head")?;
    heads
        .insert((tenant, connector), head_bytes.as_slice())
        .map_err(|error| error.to_string())?;
    Ok(head.receipt)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::connector_pack::commit::ConnectorPackCommitExt;
    use crate::connector_pack::ConnectorPackCatalogExt;
    use medulla_agent_types::{
        agent_component::AgentComponentKind, agent_component::ComponentDependency,
    };
    use medulla_catalog_types::{
        connector_pack::PackArchiveFacts, connector_pack::PackProducer,
        connector_pack::PackServerRecord, connector_pack::PACK_IMPORT_RECORD_SCHEMA_VERSION,
    };
    use medulla_types_contract::contract::BoundedVec;

    use crate::connector_pack::commit::ConnectorPackCommitPlan;

    fn commit_pack(
        store: &AgentLibraryStore,
        tenant_id: &str,
        connector: &str,
        revision: u64,
        expected_head: Option<PackHeadRef>,
        nonce: u8,
    ) -> PackImportReceipt {
        let digest = |byte| Digest256::from_bytes([byte; 32]);
        let pack_digest = digest(revision as u8);
        let record_id = format!("pack-record-{connector}-{revision}");
        let context = medulla_persistence_records::agent_fixtures::mutation_context(
            store,
            tenant_id,
            &format!(
                "connector-pack:{connector}:import:{pack_digest}:{}",
                revision - 1
            ),
            nonce,
            0,
            "connector-pack:import",
        );
        let record = PackImportRecord {
            schema_version: PACK_IMPORT_RECORD_SCHEMA_VERSION,
            tenant_id: tenant_id.to_string(),
            connector: ResourceId::new(connector).unwrap(),
            binding_revision: revision,
            record_id,
            pack_digest,
            content_digest: pack_digest,
            catalog: McpCatalogSnapshotBinding {
                configuration_revision: revision,
                catalog_generation: revision,
                snapshot_digest: digest(20 + revision as u8),
                child_connection_generation: revision,
                authorization_scope_digest: digest(40 + revision as u8),
            },
            previous_pack_digest: expected_head.as_ref().map(|head| head.pack_digest),
            server: PackServerRecord {
                name: connector.to_string(),
                contract_version: Some("1".to_string()),
                package_version: revision.to_string(),
                component: ComponentDependency {
                    component_id: format!("pack:{connector}:mcp_server:{connector}"),
                    kind: AgentComponentKind::McpServer,
                    definition_digest: format!("sha256:{}", digest(60 + revision as u8)),
                },
            },
            producer: PackProducer {
                name: "test".to_string(),
                version: "1".to_string(),
            },
            archive: PackArchiveFacts {
                length: 0,
                sha256: digest(80 + revision as u8),
            },
            importer: context.caller_principal.clone(),
            committed_at_ms: context.created_at_ms,
            pages: Vec::new(),
            warnings: BoundedVec::new(Vec::new()).unwrap(),
            object_model_shape_digest: None,
            seed: None,
            projection: PackProjectionState::Pending,
        };
        match store
            .commit_connector_pack(ConnectorPackCommitPlan {
                context,
                expected_head,
                record,
                components: Vec::new(),
                members: Vec::new(),
                holders: Vec::new(),
                evidence_ttl_ms: 3_600_000,
                release: None,
                release_evidence: None,
                conformance: None,
                proof_justifications: Vec::new(),
            })
            .unwrap()
        {
            PackImportResult::Imported { receipt } => *receipt,
            other => panic!("unexpected import result: {other:?}"),
        }
    }

    fn ledger_shape(store: &AgentLibraryStore, tenant_id: &str) -> (u64, usize, usize) {
        let read = store.connector_pack_test_read(tenant_id).unwrap();
        let batches = medulla_transaction::read_batches(&read).unwrap();
        let outbox = batches
            .iter()
            .map(|record| {
                medulla_transaction::read_outbox(&read, &record.batch.batch_id)
                    .unwrap()
                    .len()
            })
            .sum();
        (
            medulla_transaction::version(&read).unwrap(),
            batches.len(),
            outbox,
        )
    }

    fn plan() -> ConnectorPackProjectionPlan {
        ConnectorPackProjectionPlan {
            tenant_id: "tenant-a".into(),
            connector: ResourceId::new("demo").unwrap(),
            head: PackHeadRef {
                binding_revision: 7,
                pack_digest: Digest256::from_bytes([1; 32]),
            },
            catalog: McpCatalogSnapshotBinding {
                configuration_revision: 1,
                catalog_generation: 2,
                snapshot_digest: Digest256::from_bytes([2; 32]),
                child_connection_generation: 3,
                authorization_scope_digest: Digest256::from_bytes([3; 32]),
            },
            record_id: "pack-record-demo-7".into(),
            importer: "agent:pack-importer".into(),
            bodies: Vec::new(),
            source_registrations: Vec::new(),
            surface: Vec::new(),
            seed: None,
        }
    }

    #[test]
    fn projection_completion_requires_typed_terminal_identity() {
        let plan = plan();
        let (_dir, store) = medulla_persistence_records::agent_fixtures::open_agent_store();
        let context = medulla_persistence_records::agent_fixtures::mutation_context(
            &store,
            "tenant-a",
            "projection-test",
            1,
            0,
            "connector-pack:reproject",
        );
        assert!(validate_projection_identity(
            &context,
            &plan,
            &PackProjectionState::Applied {
                graph: format!("pack__{}", "a".repeat(64)),
                graph_version: 1,
            }
        )
        .is_ok());
        assert!(
            validate_projection_identity(&context, &plan, &PackProjectionState::Pending).is_err()
        );
        assert!(validate_projection_identity(
            &context,
            &plan,
            &PackProjectionState::Failed {
                code: "not a code".into(),
                detail: None,
            }
        )
        .is_err());
    }

    #[test]
    fn projection_prepare_fails_closed_without_a_head() {
        let (_dir, store) = medulla_persistence_records::agent_fixtures::open_agent_store();
        let error = store
            .prepare_connector_pack_projection("tenant-a", &ResourceId::new("demo").unwrap())
            .unwrap_err();
        assert!(error.starts_with("PACK_PROJECTION_NO_HEAD:"), "{error}");
    }

    #[test]
    fn applied_projection_replays_after_restart_without_duplicate_batch_or_outbox() {
        let dir = tempfile::tempdir().unwrap();
        let (receipt, committed_ledger) = {
            let store = AgentLibraryStore::open(dir.path().to_str().unwrap()).unwrap();
            commit_pack(&store, "tenant-a", "demo", 1, None, 1);
            let plan = store
                .prepare_connector_pack_projection("tenant-a", &ResourceId::new("demo").unwrap())
                .unwrap();
            let context = medulla_persistence_records::agent_fixtures::mutation_context(
                &store,
                "tenant-a",
                "reproject-attempt-1",
                2,
                0,
                "connector-pack:reproject",
            );
            let receipt = store
                .commit_connector_pack_projection(
                    context,
                    &plan,
                    PackProjectionState::Applied {
                        graph: format!("pack__{}", "a".repeat(64)),
                        graph_version: 11,
                    },
                )
                .unwrap();
            (receipt, ledger_shape(&store, "tenant-a"))
        };
        let reopened = AgentLibraryStore::open(dir.path().to_str().unwrap()).unwrap();
        let plan = reopened
            .prepare_connector_pack_projection("tenant-a", &ResourceId::new("demo").unwrap())
            .unwrap();
        let context = medulla_persistence_records::agent_fixtures::mutation_context(
            &reopened,
            "tenant-a",
            "reproject-attempt-1",
            3,
            0,
            "connector-pack:reproject",
        );
        let replayed = reopened
            .commit_connector_pack_projection(
                context,
                &plan,
                PackProjectionState::Applied {
                    graph: format!("pack__{}", "a".repeat(64)),
                    graph_version: 11,
                },
            )
            .unwrap();
        assert_eq!(replayed, receipt);
        assert_eq!(ledger_shape(&reopened, "tenant-a"), committed_ledger);
    }

    #[test]
    fn stale_projection_plan_cannot_advance_a_newer_head() {
        let (_dir, store) = medulla_persistence_records::agent_fixtures::open_agent_store();
        let first = commit_pack(&store, "tenant-a", "demo", 1, None, 1);
        let stale = store
            .prepare_connector_pack_projection("tenant-a", &ResourceId::new("demo").unwrap())
            .unwrap();
        commit_pack(
            &store,
            "tenant-a",
            "demo",
            2,
            Some(PackHeadRef {
                binding_revision: first.binding_revision,
                pack_digest: first.pack_digest,
            }),
            2,
        );
        let context = medulla_persistence_records::agent_fixtures::mutation_context(
            &store,
            "tenant-a",
            "stale-reproject",
            3,
            0,
            "connector-pack:reproject",
        );
        let error = store
            .commit_connector_pack_projection(
                context,
                &stale,
                PackProjectionState::Applied {
                    graph: format!("pack__{}", "a".repeat(64)),
                    graph_version: 9,
                },
            )
            .unwrap_err();
        assert!(error.starts_with("PACK_PLAN_STALE:"), "{error}");
        let status = store
            .connector_pack_status("tenant-a", &ResourceId::new("demo").unwrap())
            .unwrap();
        assert_eq!(status.head.unwrap().binding_revision, 2);
    }

    #[test]
    fn projections_that_end_together_share_a_commit_and_a_stale_one_takes_none_with_it() {
        let (_dir, store) = medulla_persistence_records::agent_fixtures::open_agent_store();
        let names = ["demo-a", "demo-b", "demo-c", "demo-d"];
        let mut plans = Vec::new();
        for (nonce, name) in (1..).zip(names) {
            commit_pack(&store, "tenant-a", name, 1, None, nonce);
            let connector = ResourceId::new(name).unwrap();
            plans.push(
                store
                    .prepare_connector_pack_projection("tenant-a", &connector)
                    .unwrap(),
            );
        }
        // Ends the projections of `plans` while the commit is held, so that they meet in one.
        let end_together = |plans: &[ConnectorPackProjectionPlan], nonce: u8| {
            std::thread::scope(|scope| {
                let held = store.hold_joined_imports();
                let ends: Vec<_> = (nonce..)
                    .zip(plans)
                    .map(|(nonce, plan)| {
                        let context = medulla_persistence_records::agent_fixtures::mutation_context(
                            &store,
                            "tenant-a",
                            &format!("reproject-{}-{nonce}", plan.connector.as_str()),
                            nonce,
                            0,
                            "connector-pack:reproject",
                        );
                        let applied = PackProjectionState::Applied {
                            graph: format!("pack__{}", plan.head.pack_digest),
                            graph_version: 9,
                        };
                        let store = &store;
                        scope.spawn(move || {
                            store.commit_connector_pack_projection(context, plan, applied)
                        })
                    })
                    .collect();
                while held.waiting() < plans.len() {
                    std::thread::yield_now();
                }
                drop(held);
                ends.into_iter()
                    .map(|end| end.join().unwrap())
                    .collect::<Vec<_>>()
            })
        };
        let visible = |name: &str| {
            let status = store
                .connector_pack_status("tenant-a", &ResourceId::new(name).unwrap())
                .unwrap();
            status.head.unwrap().visible_record_id
        };

        let both = end_together(&plans[..2], 11);
        assert!(both.iter().all(Result::is_ok), "{both:?}");
        assert_eq!(store.last_joined_commit(), 2);

        // The third plan is stale by now, and the fourth ends as if it had been alone.
        let third = plans[2].head.clone();
        commit_pack(&store, "tenant-a", "demo-c", 2, Some(third), 21);
        let mixed = end_together(&plans[2..], 31);
        assert!(mixed[0]
            .as_ref()
            .is_err_and(|error| error.starts_with("PACK_PLAN_STALE:")));
        assert!(mixed[1].is_ok(), "{mixed:?}");
        assert_eq!(visible("demo-c"), None);
        for name in ["demo-a", "demo-b", "demo-d"] {
            assert_eq!(visible(name), Some(format!("pack-record-{name}-1")));
        }
    }

    #[test]
    fn newer_pending_and_failed_head_preserves_prior_visible_record() {
        let (_dir, store) = medulla_persistence_records::agent_fixtures::open_agent_store();
        let first = commit_pack(&store, "tenant-a", "demo", 1, None, 1);
        let first_plan = store
            .prepare_connector_pack_projection("tenant-a", &ResourceId::new("demo").unwrap())
            .unwrap();
        let context = medulla_persistence_records::agent_fixtures::mutation_context(
            &store,
            "tenant-a",
            "first-visible",
            2,
            0,
            "connector-pack:reproject",
        );
        store
            .commit_connector_pack_projection(
                context,
                &first_plan,
                PackProjectionState::Applied {
                    graph: format!("pack__{}", "a".repeat(64)),
                    graph_version: 1,
                },
            )
            .unwrap();
        commit_pack(
            &store,
            "tenant-a",
            "demo",
            2,
            Some(PackHeadRef {
                binding_revision: first.binding_revision,
                pack_digest: first.pack_digest,
            }),
            3,
        );
        let second_plan = store
            .prepare_connector_pack_projection("tenant-a", &ResourceId::new("demo").unwrap())
            .unwrap();
        let pending = store
            .connector_pack_status("tenant-a", &ResourceId::new("demo").unwrap())
            .unwrap();
        assert_eq!(
            pending.head.unwrap().visible_record_id.as_deref(),
            Some(first_plan.record_id.as_str())
        );
        let context = medulla_persistence_records::agent_fixtures::mutation_context(
            &store,
            "tenant-a",
            "second-failed",
            4,
            0,
            "connector-pack:reproject",
        );
        store
            .commit_connector_pack_projection(
                context,
                &second_plan,
                PackProjectionState::Failed {
                    code: "BODY_MISSING".into(),
                    detail: Some("engine body is missing".into()),
                },
            )
            .unwrap();
        let failed = store
            .connector_pack_status("tenant-a", &ResourceId::new("demo").unwrap())
            .unwrap();
        // The failure is not swallowed: status names its code AND its cause.
        assert_eq!(
            failed.projection,
            PackProjectionState::Failed {
                code: "BODY_MISSING".into(),
                detail: Some("engine body is missing".into()),
            }
        );
        assert_eq!(
            failed.head.unwrap().visible_record_id.as_deref(),
            Some(first_plan.record_id.as_str())
        );
    }

    #[test]
    fn projection_rows_are_tenant_isolated() {
        let (_dir, store) = medulla_persistence_records::agent_fixtures::open_agent_store();
        commit_pack(&store, "tenant-a", "demo", 1, None, 1);
        commit_pack(&store, "tenant-b", "demo", 1, None, 1);
        let connector = ResourceId::new("demo").unwrap();
        let plan = store
            .prepare_connector_pack_projection("tenant-a", &connector)
            .unwrap();
        let context = medulla_persistence_records::agent_fixtures::mutation_context(
            &store,
            "tenant-a",
            "tenant-a-reproject",
            2,
            0,
            "connector-pack:reproject",
        );
        store
            .commit_connector_pack_projection(
                context,
                &plan,
                PackProjectionState::Applied {
                    graph: format!("pack__{}", "a".repeat(64)),
                    graph_version: 1,
                },
            )
            .unwrap();
        let untouched = store.connector_pack_status("tenant-b", &connector).unwrap();
        assert_eq!(untouched.projection, PackProjectionState::Pending);
        assert_eq!(untouched.head.unwrap().visible_record_id, None);
    }
}
