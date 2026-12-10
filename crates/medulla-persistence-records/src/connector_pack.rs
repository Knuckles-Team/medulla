//! Durable ConnectorPack catalog reads.
//!
//! These rows share the Agent Library owner file so a later import can commit
//! its head, members, component revisions, holders, record, receipt, and outbox
//! under one admitted write. The commit module exposes only that complete
//! admitted batch; there is no partial catalog writer that could publish a head
//! without the component and body-holder rows it names.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use medulla_agent_types::agent_library::AgentLibraryLifecycle;
use medulla_catalog_types::{
    connector_pack::ConnectorPackStatus, connector_pack::ConnectorRelationshipMapping,
    connector_pack::ConnectorSchemaMapping, connector_pack::McpCatalogSnapshotBinding,
    connector_pack::PackEntryKind, connector_pack::PackHeadView, connector_pack::PackImportReceipt,
    connector_pack::PackMemberCounts, connector_pack::PackProjectionState,
};
use medulla_types::contract::{BoundedVec, Digest256, ResourceId};

use super::agent_library::AgentLibraryStore;

/// The tenant key connector pack heads are stored and looked up under: the
/// verified tenant id exactly as pack import writes it. Import, status and
/// `SourceIngest` all call this, never a graph route's opaque carrier
/// `tenant_scope` digest (MEDULLA-TYPED-PACKS-R101.9).
pub fn pack_tenant_key(
    verified: &medulla_server_api::authority_context::VerifiedRequestContext,
) -> &str {
    verified.tenant()
}

pub mod admin;
pub mod admitted;
pub(crate) mod approval;
pub mod catalog_authority;
pub mod commit;
mod conformance;
mod declaration;
#[cfg(feature = "rdf")]
pub mod descriptor;
pub mod importer_migration;
pub(crate) mod outbox;
mod pins;
pub mod projection;
pub mod projection_retry;
pub mod release;
pub mod undecodable;
pub(crate) mod visibility;

pub use declaration::{
    decode_relationship_mappings, decode_schema_mappings, CONNECTOR_DECLARATION_URI,
};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ConnectorPackHeadRow {
    pub head: PackHeadView,
    pub receipt: PackImportReceipt,
    /// The current revision's conformance evidence (MEDULLA-TYPED-PACKS-R807), written by the
    /// import commit that wrote this head and changed only by the evidence machine. Rows
    /// written before the evidence existed carry none and read as absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub conformance_evidence:
        Option<medulla_catalog_types::connector_pack::conformance_evidence::ConformanceEvidence>,
    /// The head record's projection retry state (MEDULLA-TYPED-PACKS-R096.2): set by a
    /// failed projection, cleared when one applies. Rows written before it existed
    /// carry none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub projection_retry: Option<projection_retry::PackProjectionRetry>,
    /// The active release summary the next import is diffed against
    /// (MEDULLA-TYPED-PACKS-R107.3), written by the import commit that wrote this head.
    /// Rows written before it existed carry none and the next import has no baseline.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub release: Option<medulla_catalog_types::connector_pack::contract_version::PackRelease>,
    /// The one breaking release held behind a change request; the head never
    /// moves for it. Cleared by the next import commit.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pending_release:
        Option<medulla_catalog_types::connector_pack::contract_version::PendingPackRelease>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ConnectorPackMemberRow {
    pub uri: String,
    pub kind: PackEntryKind,
    pub entry_digest: Digest256,
    pub component_id: String,
    pub entry_revision: u64,
    pub definition_digest: String,
    pub lifecycle: AgentLibraryLifecycle,
    pub body_sha256: Digest256,
    pub engine_manifest_digest: String,
    pub body_length: u64,
    pub last_record_id: String,
    #[serde(default)]
    pub schema_mappings: Option<BTreeMap<String, ConnectorSchemaMapping>>,
    #[serde(default)]
    pub relationship_mappings: Option<BTreeMap<String, ConnectorRelationshipMapping>>,
    /// Authoritative live-read claims; old rows contain none and stay unbound.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub source_registrations: Vec<medulla_catalog_types::connector_pack::PackSourceRegistration>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ConnectorPackBindingRow {
    pub importer: ConnectorPackImporter,
    pub bound_by: String,
    pub bound_at_ms: u64,
}

/// The principal a connector's importer binding names (MEDULLA-TYPED-PACKS-R074.2).
///
/// A binding names the importer's verified agent id, never a principal persistence id. A
/// binding the importer migration could not match to any principal is `Unresolved`: its
/// connector refuses `CONNECTOR_PACK_IMPORTER_UNRESOLVED` until an administrator rebinds it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum ConnectorPackImporter {
    /// The bound importer's verified agent id.
    Agent(String),
    /// A binding no principal matched; it authorizes no importer.
    Unresolved,
}

impl ConnectorPackImporter {
    /// The bound agent id, or the typed refusal of an unresolved binding.
    pub(crate) fn agent_id(&self, connector: &ResourceId) -> Result<&str, String> {
        match self {
            Self::Agent(agent_id) => Ok(agent_id),
            Self::Unresolved => Err(format!(
                "{}: connector '{}' has an importer binding no principal resolves; an \
                 administrator must rebind it",
                medulla_catalog_types::connector_pack::PackWriteErrorCode::ConnectorPackImporterUnresolved
                    .as_str(),
                connector.as_str()
            )),
        }
    }
}

/// Liveness link committed with one component revision. Its key carries
/// `(tenant, body_sha256, component_id, entry_revision)`; the row pins the
/// engine-owned CAS manifest the read path must verify.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ConnectorPackBodyHolderRow {
    pub engine_manifest_digest: String,
    pub length: u64,
}

/// Authoritative connector mapping resolved from the current imported
/// `connector://resources` declaration, never supplied by the ingestion caller.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedConnectorSchemaMapping {
    pub mapping_reference: String,
    pub schema_mapping: ConnectorSchemaMapping,
    pub body_sha256: Digest256,
    pub entry_revision: u64,
    pub content_digest: Digest256,
    pub catalog: McpCatalogSnapshotBinding,
}

/// One digest-verified semantic body selected from a connector's visible head.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedConnectorSchemaBody {
    pub kind: PackEntryKind,
    pub uri: String,
    pub body_sha256: Digest256,
    pub engine_manifest_digest: String,
    pub length: u64,
}

/// Snapshot-bound inputs for GraphSchema.AttachPack. The body bytes remain in
/// Blob CAS and are read+verified only after this Agent Library snapshot has
/// fixed their exact visible record identity.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedConnectorSchemaHead {
    pub record_id: String,
    pub bodies: Vec<ResolvedConnectorSchemaBody>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedConnectorRelationshipMapping {
    pub relation_reference: String,
    pub relation: ConnectorRelationshipMapping,
    pub body_sha256: Digest256,
    pub entry_revision: u64,
    pub content_digest: Digest256,
    pub catalog: McpCatalogSnapshotBinding,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConnectorPackContentPointer {
    /// The complete admitted record at the pinned revision, read in the same
    /// snapshot as the body holder (MEDULLA-TYPED-PACKS-R094.2).
    pub entry: medulla_agent_types::agent_component::AgentComponentEntry,
    pub component_id: String,
    pub entry_revision: u64,
    pub definition_digest: String,
    pub body_sha256: Digest256,
    pub engine_manifest_digest: String,
    pub length: u64,
    pub media_type: String,
}

impl AgentLibraryStore {
    /// Resolve the current published Manifest revision for a checkpoint-only
    /// source observation. Even an empty poll stays bound to a live,
    /// tenant-owned connector authority without inventing a mapping receipt.
    pub fn resolve_connector_ingestion_revision(
        &self,
        tenant_id: &str,
        connector: &ResourceId,
    ) -> Result<u64, String> {
        medulla_agent_types::agent_library::validate_key(tenant_id, connector.as_str())?;
        let (head, declaration) = self.current_connector_declaration(tenant_id, connector)?;
        validate_current_declaration(&head, &declaration)?;
        Ok(declaration.entry_revision)
    }

    /// Resolve all ontology/SHACL/crosswalk members of the current *visible* pack head in
    /// one Agent Library snapshot. A committed-but-unprojected head is not
    /// attachable: using it would let GraphSchema publish schema from a pack
    /// whose component revision is still intentionally hidden.
    pub fn resolve_visible_connector_schema_head(
        &self,
        tenant_id: &str,
        connector: &ResourceId,
    ) -> Result<ResolvedConnectorSchemaHead, String> {
        medulla_agent_types::agent_library::validate_key(tenant_id, connector.as_str())?;
        let read = self.read()?;
        let heads = read.open_owner_table(medulla_storage::CONNECTOR_PACK_HEADS)?;
        let members = read.open_owner_table(medulla_storage::CONNECTOR_PACK_MEMBERS)?;
        let head = heads
            .get((tenant_id, connector.as_str()))
            .map_err(|error| error.to_string())?
            .ok_or_else(|| {
                "ATTACH_PACK_HEAD_UNAVAILABLE: connector has no pack head".to_string()
            })?;
        let head: ConnectorPackHeadRow =
            undecodable::decode_stored(head.value(), "connector pack head")?;
        if let Some(retry) = head
            .projection_retry
            .as_ref()
            .filter(|retry| retry.record_id == head.head.record_id && retry.is_terminal())
        {
            // MEDULLA-TYPED-PACKS-R096.2: a terminal projection failure refuses
            // with its own code at once; the head will not become visible.
            return Err(format!(
                "{}: connector head projection failed after {} attempts",
                retry.code, retry.attempt
            ));
        }
        let visible_record_id = head.head.visible_record_id.as_deref().ok_or_else(|| {
            "ATTACH_PACK_HEAD_NOT_VISIBLE: connector head has not completed projection".to_string()
        })?;
        if visible_record_id != head.head.record_id {
            return Err(
                "ATTACH_PACK_HEAD_NOT_VISIBLE: visible record is not the current head".to_string(),
            );
        }

        let mut bodies = Vec::new();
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
                undecodable::decode_stored(value.value(), "connector pack member")?;
            if member.lifecycle != AgentLibraryLifecycle::Published
                || member.last_record_id != visible_record_id
                || !matches!(
                    member.kind,
                    PackEntryKind::Ontology
                        | PackEntryKind::Shapes
                        | PackEntryKind::Crosswalk
                        | PackEntryKind::ExternalSchema
                )
            {
                continue;
            }
            bodies.push(ResolvedConnectorSchemaBody {
                kind: member.kind,
                uri: member.uri,
                body_sha256: member.body_sha256,
                engine_manifest_digest: member.engine_manifest_digest,
                length: member.body_length,
            });
        }
        bodies.sort_by(|left, right| left.uri.cmp(&right.uri));
        if bodies.is_empty() {
            return Err(
                "ATTACH_PACK_SCHEMA_UNAVAILABLE: visible pack has no ontology or SHACL body"
                    .to_string(),
            );
        }
        Ok(ResolvedConnectorSchemaHead {
            record_id: visible_record_id.to_string(),
            bodies,
        })
    }

    /// The physical pack graph names of every connector of `tenant_id` whose
    /// head has a completed projection, in connector order. A committed head
    /// that never projected has no readable pack graph, so it is skipped; a
    /// head whose newer record is still projecting keeps its visible graph.
    /// The served SPARQL default graph unions these graphs
    /// (MEDULLA-MEDIA-VOCAB-R655).
    pub fn visible_connector_pack_graphs(&self, tenant_id: &str) -> Result<Vec<String>, String> {
        Ok(self
            .visible_connector_pack_graph_entries(tenant_id)?
            .into_iter()
            .map(|(_, graph)| graph)
            .collect())
    }

    /// Every visible pack head of `tenant_id` as `(connector, projection graph)`,
    /// in connector order (MEDULLA-DECISION-ENGINE-R650.3).
    pub fn visible_connector_pack_graph_entries(
        &self,
        tenant_id: &str,
    ) -> Result<Vec<(String, String)>, String> {
        let read = self.read()?;
        let heads = read.open_owner_table(medulla_storage::CONNECTOR_PACK_HEADS)?;
        let mut graphs = Vec::new();
        for row in heads
            .range((tenant_id, "")..)
            .map_err(|error| error.to_string())?
        {
            let (key, value) = row.map_err(|error| error.to_string())?;
            let (row_tenant, connector) = key.value();
            if row_tenant != tenant_id {
                break;
            }
            let head: ConnectorPackHeadRow =
                undecodable::decode_stored(value.value(), "connector pack head")?;
            if head.head.visible_record_id.is_none() {
                continue;
            }
            let connector = ResourceId::new(connector).map_err(|error| error.to_string())?;
            graphs.push((
                connector.as_str().to_string(),
                medulla_catalog_types::connector_pack::ids::pack_projection_graph_name(
                    tenant_id, &connector,
                )?,
            ));
        }
        Ok(graphs)
    }

    /// The applied projection revision of the pack graph `graph` of `tenant_id`
    /// (MEDULLA-DURABLE-KERNEL-R878): the binding revision of the head when the graph
    /// exposes that head's record, and one below it while the head is still projecting.
    /// `None` when no connector of the tenant projects into `graph`.
    pub fn connector_pack_projection_watermark(
        &self,
        tenant_id: &str,
        graph: &str,
    ) -> Result<Option<u64>, String> {
        let read = self.read()?;
        let heads = read.open_owner_table(medulla_storage::CONNECTOR_PACK_HEADS)?;
        for row in heads
            .range((tenant_id, "")..)
            .map_err(|error| error.to_string())?
        {
            let (key, value) = row.map_err(|error| error.to_string())?;
            let (row_tenant, connector) = key.value();
            if row_tenant != tenant_id {
                break;
            }
            let connector = ResourceId::new(connector).map_err(|error| error.to_string())?;
            let named = medulla_catalog_types::connector_pack::ids::pack_projection_graph_name(
                tenant_id, &connector,
            )?;
            if named != graph {
                continue;
            }
            let head: ConnectorPackHeadRow =
                undecodable::decode_stored(value.value(), "connector pack head")?;
            let applied =
                head.head.visible_record_id.as_deref() == Some(head.head.record_id.as_str());
            return Ok(Some(if applied {
                head.head.binding_revision
            } else {
                head.head.binding_revision.saturating_sub(1)
            }));
        }
        Ok(None)
    }

    /// The first connector id in `required` whose pack the tenant has not imported
    /// visibly (MEDULLA-CQ-CONN-R084.7), or `None` when every required pack is
    /// visible. A connector id that cannot name a pack is as absent as one with no
    /// head; a head still projecting keeps its last visible graph and counts as
    /// imported. The order of `required` decides which absence is named.
    pub fn first_missing_visible_pack(
        &self,
        tenant_id: &str,
        required: &[String],
    ) -> Result<Option<String>, String> {
        let visible = self.visible_connector_pack_graphs(tenant_id)?;
        for id in required {
            let present = ResourceId::new(id.as_str())
                .ok()
                .and_then(|connector| {
                    medulla_catalog_types::connector_pack::ids::pack_projection_graph_name(
                        tenant_id, &connector,
                    )
                    .ok()
                })
                .is_some_and(|graph| visible.contains(&graph));
            if !present {
                return Ok(Some(id.clone()));
            }
        }
        Ok(None)
    }

    /// Current durable membership rows for one connector, in URI order.
    ///
    /// Import planning uses this snapshot to derive withdrawals and to reject
    /// resurrection of an administratively retired member. The subsequent
    /// atomic commit still compares the pack head, so this read never becomes
    /// the write authority by itself.
    pub fn connector_pack_members(
        &self,
        tenant_id: &str,
        connector: &ResourceId,
    ) -> Result<Vec<ConnectorPackMemberRow>, String> {
        self.connector_pack_members_with(tenant_id, connector, undecodable::UndecodableRows::Refuse)
    }

    /// Resolve a component revision and its engine-body holder in one Agent
    /// Library snapshot. A content reference without the exact holder is never
    /// enough to authorize a Blob read.
    pub fn connector_pack_content_pointer(
        &self,
        tenant_id: &str,
        component_id: &str,
        entry_revision: Option<u64>,
    ) -> Result<ConnectorPackContentPointer, String> {
        medulla_agent_types::agent_library::validate_key(tenant_id, component_id)?;
        let read = self.read()?;
        let heads = read.open_owner_table(medulla_storage::AGENT_COMPONENT_HEADS)?;
        let revision = match entry_revision {
            Some(revision) if revision > 0 => revision,
            Some(_) => return Err("agent component revision must be positive".to_string()),
            None => heads
                .get((tenant_id, component_id))
                .map_err(|error| error.to_string())?
                .map(|value| value.value())
                .ok_or_else(|| "agent component does not exist".to_string())?,
        };
        let revisions = read.open_owner_table(medulla_storage::AGENT_COMPONENT_REVISIONS)?;
        let entry = revisions
            .get((tenant_id, component_id, revision))
            .map_err(|error| error.to_string())?
            .ok_or_else(|| {
                "COMPONENT_REVISION_UNKNOWN: the tenant has no such revision of the component"
                    .to_string()
            })?;
        let entry: medulla_agent_types::agent_component::AgentComponentEntry =
            undecodable::decode_stored(entry.value(), "agent component revision")?;
        let body_hex = entry
            .content_ref
            .as_deref()
            .and_then(|reference| reference.strip_prefix("eg-body:sha256:"))
            .ok_or_else(|| "COMPONENT_BODY_UNAVAILABLE: revision has no engine body".to_string())?;
        let body_sha256 = Digest256::parse(body_hex)
            .map_err(|_| "COMPONENT_BODY_UNAVAILABLE: revision body reference is invalid")?;
        if entry.content_digest != format!("sha256:{body_hex}") {
            return Err("COMPONENT_BODY_UNAVAILABLE: revision body digests disagree".to_string());
        }
        let holders = read.open_owner_table(medulla_storage::CONNECTOR_PACK_BODY_HOLDERS)?;
        let holder = holders
            .get((tenant_id, body_hex, component_id, revision))
            .map_err(|error| error.to_string())?
            .ok_or_else(|| "COMPONENT_BODY_UNAVAILABLE: revision has no body holder".to_string())?;
        let holder: ConnectorPackBodyHolderRow =
            undecodable::decode_stored(holder.value(), "connector pack body holder")?;
        let media_type = entry
            .attributes
            .get(medulla_agent_types::agent_component::COMPONENT_MEDIA_TYPE_ATTRIBUTE)
            .or_else(|| entry.attributes.get("media_type"))
            .cloned()
            .unwrap_or_else(|| {
                medulla_agent_types::agent_component::DEFAULT_COMPONENT_MEDIA_TYPE.to_string()
            });
        Ok(ConnectorPackContentPointer {
            component_id: entry.component_id.clone(),
            entry_revision: entry.entry_revision,
            definition_digest: entry.definition_digest.clone(),
            body_sha256,
            engine_manifest_digest: holder.engine_manifest_digest,
            length: holder.length,
            media_type,
            entry,
        })
    }

    /// Read one connector's catalog state from one owner snapshot. A stored
    /// row that does not decode refuses with `PACK_RECORD_UNDECODABLE`.
    pub fn connector_pack_status(
        &self,
        tenant_id: &str,
        connector: &ResourceId,
    ) -> Result<ConnectorPackStatus, String> {
        self.connector_pack_status_with(tenant_id, connector, undecodable::UndecodableRows::Refuse)
    }

    /// The agent id bound to import `connector`'s packs, `None` when it has no binding. An
    /// unresolved binding refuses `CONNECTOR_PACK_IMPORTER_UNRESOLVED` (MEDULLA-TYPED-PACKS-R074.2).
    pub fn connector_pack_importer(
        &self,
        tenant_id: &str,
        connector: &ResourceId,
    ) -> Result<Option<String>, String> {
        medulla_agent_types::agent_library::validate_key(tenant_id, connector.as_str())?;
        self.connector_pack_binding(tenant_id, connector)?
            .map(|row| row.importer.agent_id(connector).map(str::to_string))
            .transpose()
    }

    /// Resolve an exact mapping reference against the current pack head.
    ///
    /// `connector:<connector>#mappings/<key>` selects one mapping the
    /// connector declared at `connector://resources`. The shorter
    /// `connector:<connector>` form is the single-map request; the resolver rejects it as
    /// `CONNECTOR_SCHEMA_MAPPING_AMBIGUOUS` unless the declaration has
    /// exactly one mapping.
    ///
    /// The decoded mapping projection was derived from the digest-verified
    /// engine body during import and commits beside the member. Callers cannot
    /// substitute mapping bytes in an ingestion request.
    pub fn resolve_connector_schema_mapping(
        &self,
        tenant_id: &str,
        connector: &ResourceId,
        mapping_reference: &str,
    ) -> Result<ResolvedConnectorSchemaMapping, String> {
        medulla_agent_types::agent_library::validate_key(tenant_id, connector.as_str())?;
        let selector = mapping_selector(connector, mapping_reference)?;
        let (head, declaration) = self.current_connector_declaration(tenant_id, connector)?;
        validate_current_declaration(&head, &declaration)?;
        let mappings = declaration.schema_mappings.as_ref().ok_or_else(|| {
            "CONNECTOR_SCHEMA_MAPPING_UNAVAILABLE: imported declaration has no decoded mappings"
                .to_string()
        })?;
        let selected = select_schema_mapping(mappings, selector)?;
        validate_selected_mapping(&selected)?;
        Ok(ResolvedConnectorSchemaMapping {
            mapping_reference: mapping_reference.to_string(),
            schema_mapping: selected,
            body_sha256: declaration.body_sha256,
            entry_revision: declaration.entry_revision,
            content_digest: head.head.content_digest,
            catalog: head.head.catalog,
        })
    }

    /// Whether the connector's current pack declares a record type mapped onto the core
    /// ontology class `class` (a bare name, a `:`-prefixed name or the full core IRI), read from
    /// the decoded `schema_mappings` of the `connector://resources` declaration
    /// (MEDULLA-MEDIA-VOCAB-R001.102.2). A connector with no imported pack, or whose declaration
    /// carries no decoded mappings, declares nothing.
    pub fn connector_declares_class(
        &self,
        tenant_id: &str,
        connector: &ResourceId,
        class: &str,
    ) -> Result<bool, String> {
        medulla_agent_types::agent_library::validate_key(tenant_id, connector.as_str())?;
        let (_, declaration) = match self.current_connector_declaration(tenant_id, connector) {
            Ok(current) => current,
            Err(refusal)
                if refusal.starts_with("UNKNOWN_MAPPING_REFERENCE")
                    || refusal.starts_with("CONNECTOR_SCHEMA_MAPPING_UNAVAILABLE") =>
            {
                return Ok(false)
            }
            Err(refusal) => return Err(refusal),
        };
        let canonical = |name: &str| {
            let name = name.trim();
            if name.contains("://") {
                name.to_string()
            } else {
                format!(
                    "{}{}",
                    medulla_types::ontology_base::CORE_NAMESPACE,
                    name.trim_start_matches(':')
                )
            }
        };
        let wanted = canonical(class);
        Ok(declaration
            .schema_mappings
            .as_ref()
            .is_some_and(|mappings| {
                mappings
                    .values()
                    .any(|mapping| canonical(&mapping.ontology_class) == wanted)
            }))
    }

    pub fn resolve_connector_relationship_mapping(
        &self,
        tenant_id: &str,
        connector: &ResourceId,
        relation_reference: &str,
    ) -> Result<ResolvedConnectorRelationshipMapping, String> {
        medulla_agent_types::agent_library::validate_key(tenant_id, connector.as_str())?;
        let key = relationship_selector(connector, relation_reference)?;
        let (head, declaration) = self.current_connector_declaration(tenant_id, connector)?;
        validate_current_declaration(&head, &declaration)?;
        let relations = declaration.relationship_mappings.as_ref().ok_or_else(|| {
            "CONNECTOR_RELATIONSHIP_UNAVAILABLE: imported declaration has no decoded relations"
                .to_string()
        })?;
        let relation = relations.get(&key).cloned().ok_or_else(|| {
            "UNKNOWN_RELATIONSHIP_REFERENCE: the ontology declares no such relation".to_string()
        })?;
        Ok(ResolvedConnectorRelationshipMapping {
            relation_reference: relation_reference.to_string(),
            relation,
            body_sha256: declaration.body_sha256,
            entry_revision: declaration.entry_revision,
            content_digest: head.head.content_digest,
            catalog: head.head.catalog,
        })
    }

    fn current_connector_declaration(
        &self,
        tenant_id: &str,
        connector: &ResourceId,
    ) -> Result<(ConnectorPackHeadRow, ConnectorPackMemberRow), String> {
        let read = self.read()?;
        let heads = read.open_owner_table(medulla_storage::CONNECTOR_PACK_HEADS)?;
        let members = read.open_owner_table(medulla_storage::CONNECTOR_PACK_MEMBERS)?;
        let head = heads
            .get((tenant_id, connector.as_str()))
            .map_err(|error| error.to_string())?
            .ok_or_else(|| {
                "UNKNOWN_MAPPING_REFERENCE: connector has no imported pack".to_string()
            })?;
        let head: ConnectorPackHeadRow =
            undecodable::decode_stored(head.value(), "connector pack head")?;
        let mut declaration = None;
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
                undecodable::decode_stored(value.value(), "connector pack member")?;
            if member.kind == PackEntryKind::Resource
                && member.uri == CONNECTOR_DECLARATION_URI
                && member.lifecycle == AgentLibraryLifecycle::Published
            {
                declaration = Some(member);
            }
        }
        declaration
            .map(|declaration| (head, declaration))
            .ok_or_else(|| {
                "CONNECTOR_SCHEMA_MAPPING_UNAVAILABLE: current connector pack has no connector://resources declaration"
                    .to_string()
            })
    }
}

fn status_from_rows(
    tenant_id: &str,
    connector: &ResourceId,
    head: Option<ConnectorPackHeadRow>,
    binding: Option<ConnectorPackBindingRow>,
    members: PackMemberCounts,
) -> Result<ConnectorPackStatus, String> {
    let projection = head
        .as_ref()
        .map(|row| row.receipt.projection.clone())
        .unwrap_or(PackProjectionState::None);
    let warnings = BoundedVec::new(
        head.as_ref()
            .map(|row| row.receipt.warnings.as_slice().to_vec())
            .unwrap_or_default(),
    )?;
    Ok(ConnectorPackStatus {
        schema_version: medulla_catalog_types::connector_pack::CONNECTOR_PACK_SCHEMA_VERSION,
        tenant_id: tenant_id.to_string(),
        connector: connector.clone(),
        head: head.as_ref().map(|row| row.head.clone()),
        members,
        last_receipt: head.map(|row| row.receipt),
        warnings,
        // An unresolved binding names no importer; import and projection refuse it.
        importer: binding.and_then(|row| match row.importer {
            ConnectorPackImporter::Agent(agent_id) => Some(agent_id),
            ConnectorPackImporter::Unresolved => None,
        }),
        projection,
    })
}

enum MappingSelector<'a> {
    Only,
    Key(&'a str),
}

fn mapping_selector<'a>(
    connector: &ResourceId,
    mapping_reference: &'a str,
) -> Result<MappingSelector<'a>, String> {
    let connector_reference = format!("connector:{}", connector.as_str());
    if mapping_reference == connector_reference {
        return Ok(MappingSelector::Only);
    }
    let keyed_prefix = format!("{connector_reference}#mappings/");
    mapping_reference
        .strip_prefix(&keyed_prefix)
        .filter(|key| valid_mapping_key(key))
        .map(MappingSelector::Key)
        .ok_or_else(|| {
            "UNKNOWN_MAPPING_REFERENCE: connector mapping reference is not current".to_string()
        })
}

fn relationship_selector(
    connector: &ResourceId,
    relation_reference: &str,
) -> Result<String, String> {
    let prefix = format!("connector:{}#relations/", connector.as_str());
    let selected = relation_reference
        .strip_prefix(&prefix)
        .and_then(|suffix| suffix.split_once('/'))
        .filter(|(resource, relation)| valid_mapping_key(resource) && valid_mapping_key(relation));
    selected
        .map(|(resource, relation)| format!("{resource}/{relation}"))
        .ok_or_else(|| {
            "UNKNOWN_RELATIONSHIP_REFERENCE: relation reference is not current".to_string()
        })
}

fn validate_current_declaration(
    head: &ConnectorPackHeadRow,
    declaration: &ConnectorPackMemberRow,
) -> Result<(), String> {
    if declaration.last_record_id != head.head.record_id {
        return Err(
            "STALE_MAPPING_REFERENCE: declaration is not from the current pack".to_string(),
        );
    }
    Ok(())
}

fn select_schema_mapping(
    mappings: &BTreeMap<String, ConnectorSchemaMapping>,
    selector: MappingSelector<'_>,
) -> Result<ConnectorSchemaMapping, String> {
    match selector {
        MappingSelector::Key(key) => mappings.get(key).cloned().ok_or_else(|| {
            "UNKNOWN_MAPPING_REFERENCE: the declaration has no mapping with that key".to_string()
        }),
        MappingSelector::Only if mappings.len() == 1 => {
            Ok(mappings.values().next().cloned().unwrap())
        }
        MappingSelector::Only => {
            Err("CONNECTOR_SCHEMA_MAPPING_AMBIGUOUS: mapping key is required".to_string())
        }
    }
}

fn validate_selected_mapping(mapping: &ConnectorSchemaMapping) -> Result<(), String> {
    if mapping.ontology_class.trim().is_empty() {
        return Err("CONNECTOR_SCHEMA_MAPPING_INVALID: mapping has no ontology class".to_string());
    }
    Ok(())
}

fn valid_mapping_key(key: &str) -> bool {
    !key.is_empty() && key.len() <= 256 && !key.bytes().any(forbidden_mapping_key_byte)
}

fn forbidden_mapping_key_byte(byte: u8) -> bool {
    byte.is_ascii_control() || byte.is_ascii_whitespace() || matches!(byte, b'/' | b'#')
}

/// Bounded owner evidence for signed refusal tests; never compiled into service builds.
#[cfg(any(test, feature = "test-support"))]
impl AgentLibraryStore {
    /// Scoped owner access for served receipt acceptance; no alternate reader.
    pub fn connector_pack_test_read(
        &self,
        tenant: &str,
    ) -> Result<medulla_storage::ScopedRead<'_, medulla_storage::AgentLibraryOwner>, String> {
        let owner = self.scope_handle(tenant)?;
        self.kernel.read_scope(&owner)
    }

    pub fn connector_pack_refusal_snapshot(&self, tenant: &str) -> serde_json::Value {
        use redb::ReadableTable;
        let read = self.read().unwrap();
        let mut tables = serde_json::Map::new();
        macro_rules! capture {
            ($table:ident) => {{
                let table = read.open_owner_table(medulla_storage::$table).unwrap();
                let rows: Vec<_> = table
                    .iter()
                    .unwrap()
                    .map(|row| {
                        let (key, value) = row.unwrap();
                        (format!("{:?}", key.value()), value.value().to_vec())
                    })
                    .collect();
                assert!(rows.len() <= 64, "bounded isolated fixture");
                tables.insert(stringify!($table).into(), serde_json::json!(rows));
            }};
        }
        capture!(CONNECTOR_PACK_HEADS);
        capture!(CONNECTOR_PACK_MEMBERS);
        capture!(CONNECTOR_PACK_IMPORTS);
        capture!(CONNECTOR_PACK_BODY_HOLDERS);
        capture!(AGENT_COMPONENT_REVISIONS);
        let heads = read
            .open_owner_table(medulla_storage::AGENT_COMPONENT_HEADS)
            .unwrap();
        let heads: Vec<_> = heads
            .iter()
            .unwrap()
            .map(|row| {
                let (key, value) = row.unwrap();
                (format!("{:?}", key.value()), value.value())
            })
            .collect();
        assert!(heads.len() <= 64, "bounded isolated fixture");
        tables.insert("AGENT_COMPONENT_HEADS".into(), serde_json::json!(heads));
        let owner = self.scope_handle(tenant).unwrap();
        let read = self.kernel.read_scope(&owner).unwrap();
        let batches = medulla_transaction::read_batches(&read).unwrap();
        assert!(batches.len() <= 64, "bounded isolated fixture");
        let outbox: Vec<_> = batches
            .iter()
            .flat_map(|record| {
                medulla_transaction::read_outbox(&read, &record.batch.batch_id).unwrap()
            })
            .collect();
        tables.insert("outbox".into(), serde_json::json!(outbox));
        serde_json::Value::Object(tables)
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;

    #[test]
    fn empty_catalog_has_an_explicit_empty_status() {
        let dir = tempfile::tempdir().unwrap();
        let store = AgentLibraryStore::open(dir.path().to_str().unwrap()).unwrap();
        let connector = ResourceId::new("test-connector").unwrap();
        let status = store.connector_pack_status("tenant-a", &connector).unwrap();
        assert!(status.head.is_none());
        assert!(status.last_receipt.is_none());
        assert_eq!(status.members, PackMemberCounts::default());
        assert_eq!(status.projection, PackProjectionState::None);
    }

    #[test]
    fn a_tenant_without_pack_heads_has_no_pack_graphs() {
        let dir = tempfile::tempdir().unwrap();
        let store = AgentLibraryStore::open(dir.path().to_str().unwrap()).unwrap();
        assert!(store
            .visible_connector_pack_graphs("tenant-a")
            .unwrap()
            .is_empty());
    }

    // proves R084.7: A competency question abstains by name when its connector pack is not
    // spec: MEDULLA-CQ-CONN-R084.7
    #[test]
    fn a_required_pack_the_tenant_never_imported_is_named_missing() {
        let dir = tempfile::tempdir().unwrap();
        let store = AgentLibraryStore::open(dir.path().to_str().unwrap()).unwrap();
        let required = vec!["finance-pack".to_string(), "doc-pack".to_string()];
        assert_eq!(
            store
                .first_missing_visible_pack("tenant-a", &required)
                .unwrap(),
            Some("finance-pack".to_string()),
            "the first required id with no visible head is named"
        );
        assert_eq!(
            store.first_missing_visible_pack("tenant-a", &[]).unwrap(),
            None,
            "a question requiring no pack never abstains"
        );
        assert_eq!(
            store
                .first_missing_visible_pack("tenant-a", &["not a pack id!".to_string()])
                .unwrap(),
            Some("not a pack id!".to_string()),
            "an id that cannot name a pack is absent"
        );
    }

    // spec: MEDULLA-TYPED-PACKS-R074.2
    #[test]
    fn the_importer_migration_rewrites_matched_bindings_and_marks_the_rest_unresolved() {
        use crate::agent_fixtures::{mutation_context, open_agent_store};
        use medulla_server_api::mutation_batch::identity_metadata::principal_persistence_id;

        let (_dir, store) = open_agent_store();
        let known = ResourceId::new("known").unwrap();
        let orphan = ResourceId::new("orphan").unwrap();
        let plant = |connector: &ResourceId, importer: &str, nonce: u8| {
            let context = mutation_context(
                &store,
                "tenant-a",
                &format!("plant:{}", connector.as_str()),
                nonce,
                0,
                "connector-pack:bind",
            );
            importer_migration::plant_earlier_binding(&store, &context, connector, importer);
        };
        plant(&known, &principal_persistence_id("agent:pack-importer"), 1);
        plant(&orphan, &principal_persistence_id("agent:long-gone"), 2);

        // Under hard cutover no reader accepts the earlier shape before the migration.
        assert!(store.connector_pack_importer("tenant-a", &known).is_err());

        let mut nonce = 10_u8;
        let mut context_for = |binding: &importer_migration::EarlierBinding| {
            nonce += 1;
            Ok(mutation_context(
                &store,
                &binding.tenant_id,
                &format!("migrate:{}", binding.connector.as_str()),
                nonce,
                0,
                "connector-pack:bind",
            ))
        };
        let principals = ["user-1", "agent:pack-importer"];
        let report = store
            .migrate_connector_pack_importers(principals, &mut context_for)
            .unwrap();
        assert_eq!(
            report,
            importer_migration::ImporterMigrationReport {
                rewritten: 1,
                unresolved: 1
            }
        );

        // A matched binding names the principal's agent id.
        assert_eq!(
            store
                .connector_pack_importer("tenant-a", &known)
                .unwrap()
                .as_deref(),
            Some("agent:pack-importer")
        );
        // An unmatched binding refuses with its typed code, and status names no importer.
        let refused = store
            .connector_pack_importer("tenant-a", &orphan)
            .unwrap_err();
        assert!(
            refused.starts_with("CONNECTOR_PACK_IMPORTER_UNRESOLVED:"),
            "{refused}"
        );
        assert_eq!(
            store
                .connector_pack_status("tenant-a", &orphan)
                .unwrap()
                .importer,
            None
        );

        // A second run finds no binding of the earlier shape and changes nothing.
        assert!(store.earlier_connector_pack_bindings().unwrap().is_empty());
        let again = store
            .migrate_connector_pack_importers(principals, &mut context_for)
            .unwrap();
        assert_eq!(
            again,
            importer_migration::ImporterMigrationReport::default()
        );
        assert_eq!(
            store
                .connector_pack_importer("tenant-a", &known)
                .unwrap()
                .as_deref(),
            Some("agent:pack-importer")
        );
    }

    #[test]
    fn mapping_reference_keys_are_bounded_and_nonblank() {
        assert!(valid_mapping_key("orders-v1"));
        assert_eq!(
            ["", "orders v1", "orders/v1", "orders#v1"].map(valid_mapping_key),
            [false; 4]
        );
    }

    #[test]
    fn relationship_reference_is_an_exact_declared_resource_path() {
        let connector = ResourceId::new("demo").unwrap();
        assert_eq!(
            relationship_selector(&connector, "connector:demo#relations/Document/contains")
                .unwrap(),
            "Document/contains"
        );
        assert!(relationship_selector(&connector, "manifest:demo#relations/contains").is_err());
        assert!(
            relationship_selector(&connector, "connector:other#relations/Document/contains")
                .is_err()
        );
    }
}
