//! What the engine holds of every connector of a tenant (MEDULLA-TYPED-PACKS-R106.11).

use medulla_catalog_types::connector_pack::overview::{
    ConnectorPackOverview, ConnectorPackOverviewRequest, ConnectorPackOverviewRow, HeldPack,
    PackCatalogProgress,
};
use medulla_catalog_types::connector_pack::CONNECTOR_PACK_SCHEMA_VERSION;
use medulla_persistence_records::agent_library::AgentLibraryStore;
use medulla_persistence_records::connector_pack_rows::{decode_stored, ConnectorPackHeadRow};
use medulla_types_contract::contract::ResourceId;

use super::importer::require_importer;

/// One page of the connectors of a tenant, read from their heads alone.
pub fn overview(
    store: &AgentLibraryStore,
    request: &ConnectorPackOverviewRequest,
    bootstrap: Option<&str>,
) -> Result<ConnectorPackOverview, String> {
    let (tenant, page) = (request.tenant_id.as_str(), request.page()?);
    let after = request.after.as_ref().map_or("", ResourceId::as_str);
    let read = store.read()?;
    let heads = read.open_owner_table(medulla_storage::CONNECTOR_PACK_HEADS)?;
    let mut connectors = Vec::new();
    let mut more = false;
    for row in heads
        .range((tenant, after)..)
        .map_err(|error| error.to_string())?
    {
        let (key, value) = row.map_err(|error| error.to_string())?;
        let (owner, name) = key.value();
        if owner != tenant {
            break;
        }
        if name == after {
            continue;
        }
        if connectors.len() == page {
            more = true;
            break;
        }
        let connector = ResourceId::new(name)?;
        // One head that this release cannot read must not hide the others.
        let head = decode_stored::<ConnectorPackHeadRow>(value.value(), "connector pack head");
        let held = head.ok().map(|head| {
            let approved = require_importer(store, tenant, &connector, bootstrap).is_ok();
            held(head, approved)
        });
        connectors.push(ConnectorPackOverviewRow { connector, held });
    }
    let last = connectors.last().map(|row| row.connector.clone());
    Ok(ConnectorPackOverview {
        schema_version: CONNECTOR_PACK_SCHEMA_VERSION,
        tenant_id: tenant.to_string(),
        connectors,
        next: last.filter(|_| more),
    })
}

fn held(row: ConnectorPackHeadRow, approved: bool) -> HeldPack {
    let catalog = row
        .catalog
        .as_ref()
        .map_or(PackCatalogProgress::Undescribed, |state| {
            let written = state.written.as_ref();
            let current = written.is_some_and(|written| {
                written.pack_digest == row.head.pack_digest && written.graph == state.graph
            });
            if current {
                PackCatalogProgress::Written
            } else {
                PackCatalogProgress::Waiting
            }
        });
    HeldPack {
        binding_revision: row.head.binding_revision,
        pack_digest: row.head.pack_digest,
        content_digest: row.head.content_digest,
        server_package_version: row.head.server_package_version,
        approved,
        projection: row.receipt.projection,
        catalog,
        failed_attempt: row.projection_retry.map(|retry| retry.code),
        evidence_digest: row
            .catalog
            .map(|state| state.statement.receipt.evidence_digest),
    }
}
