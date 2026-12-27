//! The stored rows of the ConnectorPack catalog and the decode of one stored row.
//!
//! The head, member, binding and body-holder rows share the Agent Library owner file with
//! the component revisions they name. The Agent Component layer reads the head row to gate
//! search and new pins on pack visibility, and writes the body-holder rows of a staged
//! prompt body in its own publish, so the rows live beside that layer; the catalog that
//! imports, projects and administers packs builds on them.

use std::collections::BTreeMap;

use redb::ReadableTable;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

use medulla_agent_types::agent_library::AgentLibraryLifecycle;
use medulla_catalog_types::connector_pack::contract_version::HeldPackRelease;
use medulla_catalog_types::{
    connector_pack::ConnectorRelationshipMapping, connector_pack::ConnectorSchemaMapping,
    connector_pack::PackEntryKind, connector_pack::PackHeadView, connector_pack::PackImportReceipt,
};
use medulla_types_contract::contract::Digest256;

pub mod admitted;
/// What the head row knows about the catalog of its connector.
pub mod catalog_state;
pub mod content_pointer;
pub(crate) mod joined;
/// The per-pack projection retry state the head row carries.
pub mod projection_retry;
mod source_approval;
#[cfg(any(test, feature = "test-support"))]
mod test_access;
pub(crate) mod visibility;
pub use visibility::{component_is_shown, pack_connector, pack_is_shown};

/// The registered refusal code of a stored pack row that does not decode.
pub const PACK_RECORD_UNDECODABLE: &str = "PACK_RECORD_UNDECODABLE";

/// The stored head of one connector's pack, keyed `(tenant, connector)`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ConnectorPackHeadRow {
    /// The head view readers see: the current record, its binding revision and its visibility.
    pub head: PackHeadView,
    /// The receipt of the import that wrote this head.
    pub receipt: PackImportReceipt,
    /// The head record's projection retry state (MEDULLA-TYPED-PACKS-R096.2): set by a
    /// failed projection, cleared when one applies. Rows written before it existed
    /// carry none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub projection_retry: Option<projection_retry::PackProjectionRetry>,
    /// The one breaking release held behind a change request; the head never moves for it. The
    /// next import ends the hold ([`Self::end_held_release`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pending_release:
        Option<medulla_catalog_types::connector_pack::contract_version::PendingPackRelease>,
    /// Releases whose hold ended before they served, oldest first.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub ended_releases: Vec<HeldPackRelease>,
    /// What the host stated for the catalog and what was written of it
    /// (MEDULLA-TYPED-PACKS-R106.10). An import keeps it: the assets of the replaced pack stay
    /// until those of the new one are written.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub catalog: Option<catalog_state::PackCatalogState>,
}

/// What ends the hold of a breaking release.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HoldEnd<'a> {
    /// Its change request was applied: the release serves now.
    Activated,
    /// The release of this version took its place.
    SupersededBy(&'a str),
    /// Its change request was rejected, for this reason.
    Rejected(&'a str),
}

/// What an import leaves for the reads that compare or judge the whole pack, keyed as the head it
/// was committed with. It names every tool, so it stands beside the head: a read of the state of
/// all connectors does not decode it (MEDULLA-TYPED-PACKS-R106.22).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ConnectorPackReleaseRow {
    /// The binding revision of the head it was committed with.
    pub binding_revision: u64,
    /// The active release summary the next import is diffed against
    /// (MEDULLA-TYPED-PACKS-R107.3); without one the next import has no baseline.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub release: Option<medulla_catalog_types::connector_pack::contract_version::PackRelease>,
    /// The conformance evidence of the revision (MEDULLA-TYPED-PACKS-R807), changed only by the
    /// evidence machine.
    pub conformance_evidence:
        medulla_catalog_types::connector_pack::conformance_evidence::ConformanceEvidence,
}

impl ConnectorPackHeadRow {
    /// End the hold of a breaking release, when there is one. A release that did not serve stays
    /// visible with what ended it.
    pub fn end_held_release(&mut self, end: HoldEnd<'_>) -> Result<(), String> {
        use medulla_catalog_types::connector_pack::contract_version::MAX_ENDED_RELEASES;
        use medulla_catalog_types::connector_pack::release_machine::{ReleaseEvent, ReleaseStatus};
        let Some(held) = self.pending_release.take() else {
            return Ok(());
        };
        let event = match end {
            HoldEnd::Activated => ReleaseEvent::Activate,
            HoldEnd::SupersededBy(_) => ReleaseEvent::Supersede,
            HoldEnd::Rejected(_) => ReleaseEvent::Reject,
        };
        let mut ended = held.end(event).map_err(|refused| refused.to_string())?;
        match end {
            HoldEnd::Activated => return Ok(()),
            HoldEnd::SupersededBy(next) => ended.superseded_by = Some(next.to_string()),
            HoldEnd::Rejected(reason) => ended.reason = Some(reason.to_string()),
        }
        self.ended_releases.push(ended);
        if self.ended_releases.len() > MAX_ENDED_RELEASES {
            // A rejection still answers a later import, so a superseded one leaves first.
            let superseded = |ended: &HeldPackRelease| ended.status == ReleaseStatus::Superseded;
            let oldest = self.ended_releases.iter().position(superseded);
            self.ended_releases.remove(oldest.unwrap_or(0));
        }
        Ok(())
    }
}

/// One stored member of a connector's pack, keyed `(tenant, connector, uri)`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ConnectorPackMemberRow {
    /// The member's resource URI inside the pack.
    pub uri: String,
    /// What kind of pack entry the member is.
    pub kind: PackEntryKind,
    /// The digest of the pack entry as imported.
    pub entry_digest: Digest256,
    /// The Agent Component the member was published as.
    pub component_id: String,
    /// The component revision the member names.
    pub entry_revision: u64,
    /// The definition digest of that component revision.
    pub definition_digest: String,
    /// The member's lifecycle in the Agent Library.
    pub lifecycle: AgentLibraryLifecycle,
    /// The digest of the member's body in blob storage.
    pub body_sha256: Digest256,
    /// The engine-owned storage manifest that holds the body.
    pub engine_manifest_digest: String,
    /// The body's length in bytes.
    pub body_length: u64,
    /// The import record that last wrote this member.
    pub last_record_id: String,
    /// The schema mappings the member declares, keyed by mapping reference.
    #[serde(default)]
    pub schema_mappings: Option<BTreeMap<String, ConnectorSchemaMapping>>,
    /// The relationship mappings the member declares, keyed by relation reference.
    #[serde(default)]
    pub relationship_mappings: Option<BTreeMap<String, ConnectorRelationshipMapping>>,
    /// Authoritative live-read claims; old rows contain none and stay unbound.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub source_registrations: Vec<medulla_catalog_types::connector_pack::PackSourceRegistration>,
}

/// The stored importer binding of one connector, keyed `(tenant, connector)`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ConnectorPackBindingRow {
    /// The principal bound to import the connector's pack.
    pub importer: ConnectorPackImporter,
    /// The principal that made the binding.
    pub bound_by: String,
    /// When the binding was made, in epoch milliseconds.
    pub bound_at_ms: u64,
}

/// The principal a connector's importer binding names (MEDULLA-TYPED-PACKS-R074.2).
///
/// A binding names the importer's verified agent id, never a principal persistence id. A
/// binding that names no principal is `Unresolved`: its
/// connector refuses `CONNECTOR_PACK_IMPORTER_UNRESOLVED` until an administrator rebinds it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ConnectorPackImporter {
    /// The bound importer's verified agent id.
    Agent(String),
    /// A binding no principal matched; it authorizes no importer.
    Unresolved,
}

impl ConnectorPackImporter {
    /// The bound agent id, or the typed refusal of an unresolved binding.
    pub fn agent_id(
        &self,
        connector: &medulla_types_contract::contract::ResourceId,
    ) -> Result<&str, String> {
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
    /// The engine-owned storage manifest that holds the body.
    pub engine_manifest_digest: String,
    /// The body's length in bytes.
    pub length: u64,
}

/// One body-holder row an admitted write commits beside the component revision it names.
pub struct ConnectorPackHolderCommit {
    /// The digest of the held body.
    pub body_sha256: Digest256,
    /// The component whose revision holds the body.
    pub component_id: String,
    /// The component revision that holds the body.
    pub entry_revision: u64,
    /// The stored holder row.
    pub row: ConnectorPackBodyHolderRow,
}

/// Write the body-holder rows of one admitted write; a holder that already exists must be
/// byte-identical, because retained history never changes.
pub fn apply_holders(
    write: &medulla_transaction::AdmittedOwnerWrite<'_, medulla_storage::AgentLibraryOwner>,
    tenant: &str,
    holders_to_write: &[ConnectorPackHolderCommit],
) -> Result<(), String> {
    let mut holders = write.open_table(medulla_storage::CONNECTOR_PACK_BODY_HOLDERS)?;
    for holder in holders_to_write {
        let body = holder.body_sha256.to_hex();
        let key = (
            tenant,
            body.as_str(),
            holder.component_id.as_str(),
            holder.entry_revision,
        );
        let bytes = medulla_storage_recovery::codec::encode_bounded(
            &holder.row,
            "connector pack body holder",
        )?;
        let existing = holders
            .get(key)
            .map_err(|error| error.to_string())?
            .map(|existing| existing.value().to_vec());
        match existing {
            Some(existing) if existing != bytes => {
                return Err(
                    "connector pack body holder conflicts with retained history".to_string()
                );
            }
            Some(_) => {}
            None => {
                holders
                    .insert(key, bytes.as_slice())
                    .map_err(|error| error.to_string())?;
            }
        }
    }
    Ok(())
}

/// Decode one stored connector-pack row, refusing with the typed code that
/// names the row and the decode reason.
pub fn decode_stored<T: DeserializeOwned>(bytes: &[u8], what: &str) -> Result<T, String> {
    crate::agent_row::decode_pack_with_reason(bytes).map_err(|reason| {
        // A row written in an earlier format (a different schema version) is refused by name
        // (hard cutover: MEDULLA-TYPED-PACKS-R023), never reported as a bare decode error.
        let version =
            crate::agent_row::decode_pack_with_reason::<StoredVersion>(bytes).or_else(|_| {
                crate::agent_row::decode_pack_with_reason::<StoredHeadVersion>(bytes)
                    .map(|head| head.receipt)
            });
        match version {
            Ok(StoredVersion { schema_version }) => format!(
                "{PACK_RECORD_UNDECODABLE}: stored {what} has unsupported connector pack schema \
                 version {schema_version} (current {}): re-import the pack: {reason}",
                medulla_catalog_types::connector_pack::CONNECTOR_PACK_SCHEMA_VERSION
            ),
            Err(_) => {
                format!("{PACK_RECORD_UNDECODABLE}: stored {what} does not decode: {reason}")
            }
        }
    })
}

/// The field a stored pack row leads with, read without the rest of the row.
#[derive(serde::Deserialize)]
struct StoredVersion {
    schema_version: u16,
}

/// A head row carries its version in the receipt of the import that wrote it.
#[derive(serde::Deserialize)]
struct StoredHeadVersion {
    receipt: StoredVersion,
}
