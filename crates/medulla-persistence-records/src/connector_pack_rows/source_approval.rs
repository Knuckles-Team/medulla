//! The re-check of one connector-pack source approval receipt against the current catalog.
//!
//! A trusted host binding calls this through the server's source approval seam before it
//! uses an approval, so the check reads the stored head and member rows directly.

use medulla_catalog_types::{
    connector_pack::ConnectorPackSourceApprovalResult, connector_pack::PackHeadRef,
    connector_pack::PackSourceApproval, connector_pack::CONNECTOR_PACK_SCHEMA_VERSION,
};

use crate::agent_library::AgentLibraryStore;
use medulla_connector_pack_records::connector_pack_rows::{
    ConnectorPackHeadRow, ConnectorPackMemberRow,
};

impl AgentLibraryStore {
    /// Re-read the durable approval that a trusted host binding is about to use.
    ///
    /// The result receipt is a reference, not authority: the current head,
    /// published member, body digest, and exact registration are all checked
    /// again from the Agent Library snapshot.  This keeps a stale or modified
    /// receipt from turning the request-scoped registry seam into an approval
    /// bypass.
    pub fn verify_connector_pack_source_approval(
        &self,
        receipt: &ConnectorPackSourceApprovalResult,
    ) -> Result<(), String> {
        if receipt.schema_version != CONNECTOR_PACK_SCHEMA_VERSION {
            return Err(format!(
                "SOURCE_APPROVAL_SCHEMA_MISMATCH: expected {}, got {}",
                CONNECTOR_PACK_SCHEMA_VERSION, receipt.schema_version
            ));
        }
        medulla_agent_types::agent_library::validate_key(
            &receipt.tenant_id,
            receipt.connector.as_str(),
        )?;
        medulla_catalog_types::connector_pack::validate_connector(&receipt.connector)?;
        if receipt.registration.approval != PackSourceApproval::Approved {
            return Err("SOURCE_APPROVAL_NOT_ADMITTED: registration is not approved".to_string());
        }
        if receipt.registration.connector != receipt.connector {
            return Err("SOURCE_APPROVAL_MISMATCH: registration connector differs".to_string());
        }

        let read = self.read()?;
        let heads = read.open_owner_table(medulla_storage::CONNECTOR_PACK_HEADS)?;
        let head_row = heads
            .get((receipt.tenant_id.as_str(), receipt.connector.as_str()))
            .map_err(|error| error.to_string())?
            .ok_or_else(|| "PACK_HEAD_CONFLICT: connector has no current pack head".to_string())?;
        let head: ConnectorPackHeadRow =
            medulla_connector_pack_records::connector_pack_rows::decode_stored(
                head_row.value(),
                "connector pack head",
            )?;
        let current_ref = PackHeadRef {
            binding_revision: head.head.binding_revision,
            pack_digest: head.head.pack_digest,
        };
        if current_ref != receipt.head {
            return Err("PACK_HEAD_CONFLICT: source approval receipt is stale".to_string());
        }

        let members = read.open_owner_table(medulla_storage::CONNECTOR_PACK_MEMBERS)?;
        let mut current_member = None;
        for row in members
            .range((receipt.tenant_id.as_str(), receipt.connector.as_str(), "")..)
            .map_err(|error| error.to_string())?
        {
            let (key, value) = row.map_err(|error| error.to_string())?;
            let (tenant, connector, uri) = key.value();
            if tenant != receipt.tenant_id || connector != receipt.connector.as_str() {
                break;
            }
            if uri != receipt.registration.resource_uri {
                continue;
            }
            current_member = Some(
                medulla_connector_pack_records::connector_pack_rows::decode_stored::<
                    ConnectorPackMemberRow,
                >(value.value(), "connector pack member")?,
            );
            break;
        }
        let member = current_member.ok_or_else(|| {
            format!(
                "SOURCE_REGISTRATION_NOT_FOUND: resource {} is not current",
                receipt.registration.resource_uri
            )
        })?;
        if member.last_record_id != head.head.record_id
            || member.lifecycle
                != medulla_agent_types::agent_library::AgentLibraryLifecycle::Published
        {
            return Err(
                "SOURCE_REGISTRATION_NOT_FOUND: source member is not on the current published head"
                    .to_string(),
            );
        }
        if member.body_sha256 != receipt.contract_digest {
            return Err(format!(
                "SOURCE_CONTRACT_MISMATCH: current body digest is {}, receipt names {}",
                member.body_sha256, receipt.contract_digest
            ));
        }
        if !member
            .source_registrations
            .iter()
            .any(|registration| registration == &receipt.registration)
        {
            return Err(
                "SOURCE_REGISTRATION_NOT_FOUND: approved registration is not current".to_string(),
            );
        }
        Ok(())
    }
}

impl medulla_server_api::api::persistence::SourceApprovalStore for AgentLibraryStore {
    fn verify_connector_pack_source_approval(
        &self,
        receipt: &ConnectorPackSourceApprovalResult,
    ) -> Result<(), String> {
        AgentLibraryStore::verify_connector_pack_source_approval(self, receipt)
    }
}
