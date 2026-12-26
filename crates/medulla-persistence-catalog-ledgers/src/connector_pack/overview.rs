//! What the engine holds of every connector of a tenant (MEDULLA-TYPED-PACKS-R106.11).

use medulla_catalog_types::connector_pack::overview::{
    ConnectorPackOverview, ConnectorPackOverviewRequest, ConnectorPackOverviewRow, HeldPack,
    PackCatalogProgress,
};
use medulla_catalog_types::connector_pack::CONNECTOR_PACK_SCHEMA_VERSION;
use medulla_connector_pack_records::connector_pack_rows::catalog_state::PackCatalogState;
use medulla_connector_pack_records::connector_pack_rows::{decode_stored, ConnectorPackHeadRow};
use medulla_method_contract::contract::ResourceId;
use medulla_persistence_records::agent_library::AgentLibraryStore;

use super::admin::ConnectorPackAdminExt;
use super::importer::require_importer;

/// One page of the connectors of a tenant, read from their heads alone.
pub fn overview(
    store: &AgentLibraryStore,
    request: &ConnectorPackOverviewRequest,
    bootstrap: Option<&str>,
) -> Result<ConnectorPackOverview, String> {
    let (tenant, page) = (request.tenant_id.as_str(), request.page()?);
    let after = request.after.as_ref().map_or("", ResourceId::as_str);
    let pairs = store.look_alike_connectors(tenant)?;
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
        let look_alikes = look_alikes_of(&pairs, connector.as_str());
        connectors.push(ConnectorPackOverviewRow {
            connector,
            held,
            look_alikes,
        });
    }
    let last = connectors.last().map(|row| row.connector.clone());
    Ok(ConnectorPackOverview {
        schema_version: CONNECTOR_PACK_SCHEMA_VERSION,
        tenant_id: tenant.to_string(),
        connectors,
        next: last.filter(|_| more),
    })
}

/// The other names of the pairs that hold `name`.
pub(super) fn look_alikes_of(pairs: &[[String; 2]], name: &str) -> Vec<String> {
    let own = pairs
        .iter()
        .filter(|pair| pair.iter().any(|one| one == name));
    own.flatten().filter(|one| *one != name).cloned().collect()
}

fn held(row: ConnectorPackHeadRow, approved: bool) -> HeldPack {
    let catalog = row.catalog.as_ref();
    let of_catalog = catalog.and_then(PackCatalogState::retry);
    let failed = row.graph_retry().or(of_catalog);
    let failed_attempt = failed.map(|retry| retry.code.clone());
    let failed_detail = failed.and_then(|retry| retry.detail.clone());
    let again = failed.filter(|retry| !retry.is_terminal());
    let next_attempt_ms = again.map(|retry| retry.next_attempt_ms);
    let written = catalog.and_then(PackCatalogState::written);
    let redacted = written.map(|written| written.redacted.clone());
    let refused = written.map(|written| written.refused_classes.clone());
    let progress = catalog.map_or(PackCatalogProgress::Undescribed, PackCatalogState::state);
    HeldPack {
        binding_revision: row.head.binding_revision,
        pack_digest: row.head.pack_digest,
        content_digest: row.head.content_digest,
        server_package_version: row.head.server_package_version,
        approved,
        projection: row.receipt.projection,
        catalog: progress,
        failed_attempt,
        failed_detail,
        next_attempt_ms,
        redacted: redacted.unwrap_or_default(),
        refused_classes: refused.unwrap_or_default(),
        evidence_digest: row
            .catalog
            .map(|state| state.stated.statement.receipt.evidence_digest),
    }
}
