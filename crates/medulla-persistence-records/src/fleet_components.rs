//! Fleet catalog reads over the AgentComponent owner (EH-345).
//!
//! The fleet catalog stores no content of its own: a connector's tools,
//! prompts, resources and skills are the `AgentComponent` records its pack
//! published, keyed `mcp:<connector>/<kind>/<name>`. This is the one read the
//! projection needs from the owner -- every HEAD revision under one exact key
//! prefix of one tenant -- decoded by the component layer's own decoder, so the
//! fleet catalog cannot come to disagree with `AgentComponent.Current` about
//! what a record says.

use std::ops::ControlFlow;

use medulla_agent_types::agent_component::AgentComponentEntry;

use super::agent_component::{
    component_tables, head_revision_row, scan_tenant_heads, ComponentLayer,
};
use super::agent_library::AgentLibraryStore;
use super::agent_revision::decode_revision;

impl AgentLibraryStore {
    /// Every HEAD revision whose id starts with `prefix` in `tenant_id`, in id
    /// order, whatever its lifecycle -- the caller decides what is served.
    ///
    /// Refuses by name past `max_rows` rather than returning a truncated set:
    /// the fleet projection digests and counts what this returns, and a silent
    /// truncation would page a catalog that does not exist.
    pub fn component_heads_with_prefix(
        &self,
        tenant_id: &str,
        prefix: &str,
        max_rows: usize,
    ) -> Result<Vec<AgentComponentEntry>, String> {
        let tables = component_tables();
        let read = self.read()?;
        let heads = read.open_owner_table(tables.heads)?;
        let revisions = read.open_owner_table(tables.revisions)?;
        let mut entries = Vec::new();
        scan_tenant_heads(&heads, tenant_id, prefix, |component_id, head_revision| {
            if !component_id.starts_with(prefix) {
                return Ok(ControlFlow::Break(()));
            }
            if entries.len() == max_rows {
                return Err(format!(
                    "FLEET_SNAPSHOT_TOO_LARGE: more than {max_rows} components under '{prefix}'"
                ));
            }
            let revision = head_revision_row(&revisions, tenant_id, component_id, head_revision)?;
            entries.push(decode_revision::<ComponentLayer>(revision.value())?);
            Ok(ControlFlow::Continue(()))
        })?;
        Ok(entries)
    }

    /// The head of every component of the tenant, in id order, without reading what it holds:
    /// what a derived index compares to learn which components changed. A pack component is
    /// `visible` while its connector's pack is, as in a component search.
    pub fn component_heads(&self, tenant_id: &str) -> Result<Vec<ComponentHead>, String> {
        let read = self.read()?;
        let heads = read.open_owner_table(component_tables().heads)?;
        let pack_heads = read.open_owner_table(medulla_storage::CONNECTOR_PACK_HEADS)?;
        let mut packs = medulla_connector_pack_records::connector_pack_rows::visibility::PackVisibility::default();
        let mut found = Vec::new();
        scan_tenant_heads(&heads, tenant_id, "", |component_id, revision| {
            let visible = packs.visible(component_id, |connector| {
                Ok(pack_heads
                    .get((tenant_id, connector))
                    .map_err(|error| error.to_string())?
                    .map(|row| row.value().to_vec()))
            })?;
            found.push(ComponentHead {
                component_id: component_id.to_string(),
                revision,
                visible,
            });
            Ok(ControlFlow::Continue(()))
        })?;
        Ok(found)
    }

    /// Hand each named revision to `visit`. A revision never changes, so the answer belongs to
    /// the heads it was read for, whatever was committed since.
    pub fn components_at<'a>(
        &self,
        tenant_id: &str,
        wanted: impl IntoIterator<Item = &'a ComponentHead>,
        mut visit: impl FnMut(&'a ComponentHead, AgentComponentEntry),
    ) -> Result<(), String> {
        let read = self.read()?;
        let revisions = read.open_owner_table(component_tables().revisions)?;
        for head in wanted {
            let row = head_revision_row(&revisions, tenant_id, &head.component_id, head.revision)?;
            visit(head, decode_revision::<ComponentLayer>(row.value())?);
        }
        Ok(())
    }
}

/// One component's current revision and whether a search may answer it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ComponentHead {
    pub component_id: String,
    pub revision: u64,
    pub visible: bool,
}

#[cfg(test)]
pub mod tests {
    use super::*;

    #[test]
    fn an_empty_owner_answers_no_members_rather_than_an_error() {
        let dir = tempfile::tempdir().unwrap();
        let store = AgentLibraryStore::open(dir.path().to_str().unwrap()).unwrap();
        let members = store
            .component_heads_with_prefix("tenant-a", "mcp:github/tool/", 16)
            .unwrap();
        assert!(members.is_empty());
    }
}
