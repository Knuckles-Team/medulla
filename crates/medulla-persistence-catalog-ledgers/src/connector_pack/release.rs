//! MEDULLA-TYPED-PACKS-R107.3: the active release summary and the one pending
//! breaking release of a connector pack.
//!
//! Both live on the connector's head row. The import commit writes the active
//! summary with the head it moves. A breaking release never moves the head: it
//! is stored here as the head's pending release, by the one write
//! [`AgentLibraryStore::hold_connector_pack_release`], and the next import
//! commit clears it.

use medulla_agent_types::agent_library::AgentLibraryMutationContext;
use medulla_catalog_types::connector_pack::contract_version::{PackRelease, PendingPackRelease};
use medulla_catalog_types::connector_pack::PackHeadRef;
use medulla_mutation_types::mutation_scope::DurabilityDomain;
use medulla_mutation_types::mutation_scope::MutationSurface;
use medulla_protocol_types::mutation_batch::MutationOperation;
use medulla_protocol_types::protocol::Method;
use medulla_types_contract::contract::{Digest256, ResourceId};
use redb::ReadableTable;

use super::undecodable::UndecodableRows;
use super::ConnectorPackHeadRow;
use medulla_persistence_records::agent_library::AgentLibraryStore;
use medulla_persistence_records::connector_pack_rows::admitted::{
    PackWriteEffects, PackWriteIdentity,
};

const RELEASE_HOLD_RESULT_SCHEMA_ID: &str = "connector-pack-release-hold-result.v1";

/// The active and held releases of a connector pack, over the Agent Library store.
pub trait ConnectorPackReleaseExt {
    /// The release summary the connector's current head activated, read under
    /// the verified tenant's key. A connector with no head, or a head written
    /// before summaries existed, has none: the next import has no baseline. A head that no
    /// longer decodes is replaced by that import (MEDULLA-TYPED-PACKS-R041.2), so it has no
    /// baseline either.
    fn connector_pack_release(
        &self,
        tenant_id: &str,
        connector: &ResourceId,
    ) -> Result<Option<PackRelease>, String>;

    /// The breaking release held behind a change request, if any.
    fn connector_pack_pending_release(
        &self,
        tenant_id: &str,
        connector: &ResourceId,
    ) -> Result<Option<PendingPackRelease>, String>;

    /// Store `pending` on the connector's head row in one admitted write. The
    /// write is a compare-and-set on the head: a head that moved since the diff
    /// read it refuses `PACK_HEAD_CONFLICT`, and nothing but the pending field
    /// of the row changes, so the active release keeps serving.
    fn hold_connector_pack_release(
        &self,
        context: AgentLibraryMutationContext,
        connector: &ResourceId,
        expected_head: &PackHeadRef,
        pending: PendingPackRelease,
    ) -> Result<PendingPackRelease, String>;
}

impl ConnectorPackReleaseExt for AgentLibraryStore {
    fn connector_pack_release(
        &self,
        tenant_id: &str,
        connector: &ResourceId,
    ) -> Result<Option<PackRelease>, String> {
        Ok(
            connector_pack_head_row(self, tenant_id, connector, UndecodableRows::Replace)?
                .and_then(|head| head.release),
        )
    }

    fn connector_pack_pending_release(
        &self,
        tenant_id: &str,
        connector: &ResourceId,
    ) -> Result<Option<PendingPackRelease>, String> {
        Ok(
            connector_pack_head_row(self, tenant_id, connector, UndecodableRows::Refuse)?
                .and_then(|head| head.pending_release),
        )
    }

    fn hold_connector_pack_release(
        &self,
        context: AgentLibraryMutationContext,
        connector: &ResourceId,
        expected_head: &PackHeadRef,
        pending: PendingPackRelease,
    ) -> Result<PendingPackRelease, String> {
        medulla_agent_types::agent_library::validate_key(&context.tenant_id, connector.as_str())?;
        medulla_catalog_types::connector_pack::validate_connector(connector)?;
        pending.validate().map_err(|error| error.to_string())?;
        let discriminator = Digest256::framed(
            b"eg/connector-pack-release-hold/v1",
            &[
                connector.as_str().as_bytes(),
                pending.pack_digest.to_hex().as_bytes(),
            ],
        )
        .map(Digest256::to_hex)?;
        let identity = PackWriteIdentity {
            purpose: "connector-pack:release-hold",
            kind: "connector-pack-release-hold",
            slug: "connector-pack-release-hold",
            subject: connector.as_str(),
            revision: expected_head.binding_revision,
            discriminator: Some(&discriminator),
            result_schema: RELEASE_HOLD_RESULT_SCHEMA_ID,
            noun: "connector pack release hold",
        };
        let effects = PackWriteEffects {
            operations: vec![MutationOperation {
                ordinal: 0,
                surface: MutationSurface::Lifecycle,
                domain: DurabilityDomain::ControlPlane,
                method: Method::ApplyMutation {
                    event_type: "connector_pack_release_hold".to_string(),
                    query: format!("{}:{discriminator}", connector.as_str()),
                    idempotency_key: None,
                },
            }],
            outbox: Vec::new(),
        };
        let tenant = context.tenant_id.clone();
        self.commit_pack_write(&context, identity, effects, |write, _staged| {
            let mut heads = write.open_table(medulla_storage::CONNECTOR_PACK_HEADS)?;
            let current = heads
                .get((tenant.as_str(), connector.as_str()))
                .map_err(|error| error.to_string())?
                .ok_or_else(|| "PACK_HEAD_CONFLICT: connector pack head is absent".to_string())?;
            let mut head: ConnectorPackHeadRow =
                medulla_persistence_records::connector_pack_rows::decode_stored(
                    current.value(),
                    "connector pack head",
                )?;
            drop(current);
            if head.head.binding_revision != expected_head.binding_revision
                || head.head.pack_digest != expected_head.pack_digest
            {
                return Err("PACK_HEAD_CONFLICT: connector pack head changed".to_string());
            }
            head.pending_release = Some(pending.clone());
            let bytes =
                medulla_storage_recovery::codec::encode_bounded(&head, "connector pack head")?;
            heads
                .insert((tenant.as_str(), connector.as_str()), bytes.as_slice())
                .map_err(|error| error.to_string())?;
            Ok(pending.clone())
        })
    }
}

fn connector_pack_head_row(
    store: &AgentLibraryStore,
    tenant_id: &str,
    connector: &ResourceId,
    mode: UndecodableRows,
) -> Result<Option<ConnectorPackHeadRow>, String> {
    medulla_agent_types::agent_library::validate_key(tenant_id, connector.as_str())?;
    let read = store.read()?;
    let heads = read.open_owner_table(medulla_storage::CONNECTOR_PACK_HEADS)?;
    let Some(row) = heads
        .get((tenant_id, connector.as_str()))
        .map_err(|error| error.to_string())?
    else {
        return Ok(None);
    };
    match medulla_persistence_records::connector_pack_rows::decode_stored(
        row.value(),
        "connector pack head",
    ) {
        Ok(head) => Ok(Some(head)),
        Err(_) if mode == UndecodableRows::Replace => Ok(None),
        Err(error) => Err(error),
    }
}
