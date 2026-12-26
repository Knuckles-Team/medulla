//! What a catalog read must not answer: packs nobody may import any more and retired members
//! (MEDULLA-TYPED-PACKS-R106.9).
//!
//! Only a changed importer binding and a retirement can withdraw something or give it back, so
//! the list is kept in memory and built again after one of the two. It is derived state of this
//! library handle.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use medulla_agent_types::agent_library::AgentLibraryLifecycle;
use medulla_catalog_types::connector_pack::PackEntryKind;
use medulla_kernel::lock_recovery::LockRecovery;
use medulla_method_contract::contract::ResourceId;
use medulla_persistence_records::agent_library::AgentLibraryStore;
use medulla_protocol_value_rules::change_envelope::material::asset_name;

use super::describe::ConnectorPackDescribeExt;
use super::importer::require_importer;
use super::ConnectorPackCatalogExt;

/// The withdrawn connectors and members of one tenant.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Withdrawn {
    /// Connectors whose pack nobody may import.
    pub connectors: Vec<String>,
    /// Retired members of the other connectors, by the name their node has.
    pub members: Vec<(String, PackEntryKind, String)>,
}

#[derive(Default)]
struct Kept {
    /// Counts the changes that can withdraw something.
    changes: AtomicU64,
    /// The list of each tenant, with the count it was built at.
    lists: Mutex<HashMap<String, (u64, Arc<Withdrawn>)>>,
}

const SLOT: &str = "withdrawn connector packs";

/// Have the next read build the list again. Called when a binding change or a retirement is
/// durable and before it is answered.
pub(super) fn changed(store: &AgentLibraryStore) {
    let kept = store.derived_slot::<Kept>(SLOT);
    kept.changes.fetch_add(1, Ordering::AcqRel);
}

/// What the catalog reads of `tenant` leave out now. `bootstrap` is the importer setting of the
/// running engine, which does not change while it runs.
pub fn withdrawn(
    store: &AgentLibraryStore,
    tenant: &str,
    bootstrap: Option<&str>,
) -> Result<Arc<Withdrawn>, String> {
    let kept = store.derived_slot::<Kept>(SLOT);
    // Counted before the store is read: a change during the build has the next read build again.
    let changes = kept.changes.load(Ordering::Acquire);
    let known = {
        let lists = kept.lists.lock_or_panic(SLOT);
        lists.get(tenant).cloned()
    };
    if let Some((_, list)) = known.filter(|(at, _)| *at == changes) {
        return Ok(list);
    }
    let list = Arc::new(build(store, tenant, bootstrap)?);
    let mut lists = kept.lists.lock_or_panic(SLOT);
    lists.insert(tenant.to_string(), (changes, Arc::clone(&list)));
    Ok(list)
}

fn build(
    store: &AgentLibraryStore,
    tenant: &str,
    bootstrap: Option<&str>,
) -> Result<Withdrawn, String> {
    let mut found = Withdrawn::default();
    for name in store.connector_names(tenant)? {
        let connector = ResourceId::new(name.as_str())?;
        if require_importer(store, tenant, &connector, bootstrap).is_err() {
            found.connectors.push(name);
            continue;
        }
        for member in store.connector_pack_members(tenant, &connector)? {
            if member.lifecycle == AgentLibraryLifecycle::Retired {
                let known_as = member_name(member.kind, &member.uri)?;
                let entry = entry_name(&member.component_id).unwrap_or_else(|| known_as.clone());
                let asset = asset_name(&known_as, &entry);
                found.members.push((name.clone(), member.kind, asset));
            }
        }
    }
    Ok(found)
}

/// The name the server gives a member, which the id of its component ends with.
pub fn entry_name(component_id: &str) -> Option<String> {
    let name = component_id.rsplit('/').next()?;
    medulla_catalog_types::connector_pack::ids::unescape_pack_name(name).ok()
}

/// The name of a tool, prompt or skill as its pack declares it, from its URI:
/// `tool://<connector>/<name>`, `prompt://<connector>/<name>` and `skill://<name>/SKILL.md`. A
/// resource is asked for by its whole URI, so that is its name.
pub fn member_name(kind: PackEntryKind, uri: &str) -> Result<String, String> {
    if matches!(
        kind,
        PackEntryKind::Resource | PackEntryKind::ResourceTemplate
    ) {
        return Ok(uri.to_string());
    }
    let path = uri.split_once("://").map_or("", |(_, path)| path);
    let (first, last) = path.split_once('/').unwrap_or((path, path));
    let name = if kind == PackEntryKind::Skill {
        first
    } else {
        last
    };
    medulla_catalog_types::connector_pack::ids::unescape_pack_name(name)
}
