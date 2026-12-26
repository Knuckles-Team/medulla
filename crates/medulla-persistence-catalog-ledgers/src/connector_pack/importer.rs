//! Who may import the pack of a connector now (MEDULLA-TYPED-PACKS-R074.2).
//!
//! The import, the statement of a host and the reads of the catalog ask the same question here:
//! a pack stands as long as somebody may import it.

use medulla_method_contract::contract::ResourceId;
use medulla_persistence_records::agent_library::AgentLibraryStore;

use super::admin::PERSISTENCE_ID_PREFIX;
use super::ConnectorPackCatalogExt;

/// The importer of a connector, if anybody is: the agent its binding names, else the operator's
/// bootstrap importer. An unresolved binding refuses CONNECTOR_PACK_IMPORTER_UNRESOLVED.
pub fn current_importer(
    store: &AgentLibraryStore,
    tenant: &str,
    connector: &ResourceId,
    bootstrap: Option<&str>,
) -> Result<Option<String>, String> {
    let bound = store.connector_pack_importer(tenant, connector)?;
    Ok(bound.or_else(|| bootstrap_importer(bootstrap?, connector.as_str())))
}

/// Refuse a connector nobody may import now. An importer named by a hash is nobody.
pub fn require_importer(
    store: &AgentLibraryStore,
    tenant: &str,
    connector: &ResourceId,
    bootstrap: Option<&str>,
) -> Result<(), String> {
    current_importer(store, tenant, connector, bootstrap)?
        .filter(|importer| !importer.starts_with(PERSISTENCE_ID_PREFIX))
        .map(drop)
        .ok_or_else(|| format!("connector '{}' has no importer", connector.as_str()))
}

/// The operator's bootstrap importer for a connector with no binding, from
/// `MEDULLA_CONNECTOR_PACK_IMPORTERS=<connector>=<agent id>,*=<agent id>` as the state read it
/// once (`ServerState::connector_pack_importers`). Each value is a verified agent id
/// (MEDULLA-TYPED-PACKS-R074.2), never a principal persistence id.
fn bootstrap_importer(configured: &str, connector: &str) -> Option<String> {
    let mut fallback = None;
    for entry in configured.split(',') {
        let (name, principal) = entry.trim().split_once('=')?;
        if principal.trim().is_empty() {
            continue;
        }
        if name.trim() == connector {
            return Some(principal.trim().to_string());
        }
        if name.trim() == "*" {
            fallback = Some(principal.trim().to_string());
        }
    }
    fallback
}
