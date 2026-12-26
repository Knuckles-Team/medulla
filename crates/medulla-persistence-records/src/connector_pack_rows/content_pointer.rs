//! The engine-body pointer of one Agent Component revision.
//!
//! A content reference without the exact body-holder row is never enough to
//! authorize a blob read, so the revision and its holder are read from one Agent
//! Library snapshot. Natively published prompts and imported pack members both
//! hold their bodies this way.

use medulla_method_contract::contract::Digest256;

use crate::agent_library::AgentLibraryStore;
use medulla_connector_pack_records::connector_pack_rows::ConnectorPackBodyHolderRow;

/// One component revision's engine body, resolved with its holder in one snapshot.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConnectorPackContentPointer {
    /// The complete admitted record at the pinned revision, read in the same
    /// snapshot as the body holder (MEDULLA-TYPED-PACKS-R094.2).
    pub entry: medulla_agent_types::agent_component::AgentComponentEntry,
    /// The component the body belongs to.
    pub component_id: String,
    /// The component revision that holds the body.
    pub entry_revision: u64,
    /// The definition digest of that revision.
    pub definition_digest: String,
    /// The digest of the body in blob storage.
    pub body_sha256: Digest256,
    /// The engine-owned storage manifest that holds the body.
    pub engine_manifest_digest: String,
    /// The body's length in bytes.
    pub length: u64,
    /// The body's media type, from the revision's attributes or the default.
    pub media_type: String,
}

impl AgentLibraryStore {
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
            medulla_connector_pack_records::connector_pack_rows::decode_stored(
                entry.value(),
                "agent component revision",
            )?;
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
            medulla_connector_pack_records::connector_pack_rows::decode_stored(
                holder.value(),
                "connector pack body holder",
            )?;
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
}
