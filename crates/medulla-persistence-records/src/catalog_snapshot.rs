//! One state of the Agent Library, read as the relations of the connector catalog
//! (MEDULLA-TYPED-PACKS-R106.17).
//!
//! Every scan of a [`CatalogSnapshot`] reads the same state, so a join of two relations never
//! meets a pack in one and not in the other. A component is shown while the head of its connector
//! is visible, as in every other read of the catalog.

use std::ops::ControlFlow;

use medulla_agent_types::agent_component::AgentComponentEntry;
use medulla_agent_types::agent_library::AgentLibraryLifecycle;
use medulla_agent_types::agent_template::{AgentTemplateEntry, TemplateOrigin};
use medulla_catalog_types::connector_pack::PACK_COMPONENT_ID_PREFIX;
use redb::ReadOnlyTable;

use crate::agent_component::{
    component_tables, head_revision_row, scan_tenant_heads, ComponentLayer,
};
use crate::agent_library::AgentLibraryStore;
use crate::agent_revision::decode_revision;
use crate::agent_template::TemplateLayer;
use medulla_connector_pack_records::connector_pack_rows::visibility::PackVisibility;
use medulla_connector_pack_records::connector_pack_rows::{
    decode_stored, ConnectorPackBodyHolderRow, ConnectorPackHeadRow,
};

type Heads = ReadOnlyTable<(&'static str, &'static str), u64>;
type Revisions = ReadOnlyTable<(&'static str, &'static str, u64), &'static [u8]>;

/// The catalog records of one tenant at one state of the library.
pub struct CatalogSnapshot {
    tenant_id: String,
    components: (Heads, Revisions),
    templates: (Heads, Revisions),
    packs: ReadOnlyTable<(&'static str, &'static str), &'static [u8]>,
    holders: ReadOnlyTable<(&'static str, &'static str, &'static str, u64), &'static [u8]>,
}

impl AgentLibraryStore {
    /// The catalog records of `tenant_id` as they are now.
    pub fn catalog_snapshot(&self, tenant_id: &str) -> Result<CatalogSnapshot, String> {
        let read = self.read()?;
        let components = component_tables();
        Ok(CatalogSnapshot {
            tenant_id: tenant_id.to_string(),
            components: (
                read.open_owner_table(components.heads)?,
                read.open_owner_table(components.revisions)?,
            ),
            templates: (
                read.open_owner_table(medulla_storage::AGENT_TEMPLATE_HEADS)?,
                read.open_owner_table(medulla_storage::AGENT_TEMPLATE_REVISIONS)?,
            ),
            packs: read.open_owner_table(medulla_storage::CONNECTOR_PACK_HEADS)?,
            holders: read.open_owner_table(medulla_storage::CONNECTOR_PACK_BODY_HOLDERS)?,
        })
    }
}

impl CatalogSnapshot {
    /// Whose records these are.
    pub fn tenant_id(&self) -> &str {
        &self.tenant_id
    }

    fn pack_head(&self, connector: &str) -> Result<Option<Vec<u8>>, String> {
        let row = self.packs.get((self.tenant_id.as_str(), connector));
        let row = row.map_err(|error| error.to_string())?;
        Ok(row.map(|value| value.value().to_vec()))
    }

    /// The names of the tenant's connectors, in order.
    pub fn connectors(&self) -> Result<Vec<String>, String> {
        let mut names = Vec::new();
        let from = (self.tenant_id.as_str(), "");
        let rows = self.packs.range(from..);
        for row in rows.map_err(|error| error.to_string())? {
            let (key, _) = row.map_err(|error| error.to_string())?;
            let (tenant, connector) = key.value();
            if tenant != self.tenant_id {
                break;
            }
            names.push(connector.to_string());
        }
        Ok(names)
    }

    /// The head of `connector` and whether its members are shown; none when no pack has one, or
    /// one that this release cannot read.
    pub fn head(&self, connector: &str) -> Result<Option<(ConnectorPackHeadRow, bool)>, String> {
        let Some(bytes) = self.pack_head(connector)? else {
            return Ok(None);
        };
        let Ok(head) = decode_stored::<ConnectorPackHeadRow>(&bytes, "connector pack head") else {
            return Ok(None);
        };
        let member = format!("{PACK_COMPONENT_ID_PREFIX}{connector}/");
        let shown = PackVisibility::default().visible(&member, |_| Ok(Some(bytes)))?;
        Ok(Some((head, shown)))
    }

    /// Visit the current components whose id starts with `prefix` and comes behind `after`, in the
    /// order of their ids and whatever their lifecycle and their pack, until `visit` breaks.
    pub fn heads(
        &self,
        prefix: &str,
        after: Option<&str>,
        mut visit: impl FnMut(AgentComponentEntry) -> Result<ControlFlow<()>, String>,
    ) -> Result<(), String> {
        let (heads, revisions) = &self.components;
        let tenant = self.tenant_id.as_str();
        let start = after.map_or(prefix, |after| after.max(prefix));
        scan_tenant_heads(heads, tenant, start, |component_id, revision| {
            if !component_id.starts_with(prefix) {
                return Ok(ControlFlow::Break(()));
            }
            if after == Some(component_id) {
                return Ok(ControlFlow::Continue(()));
            }
            let row = head_revision_row(revisions, tenant, component_id, revision)?;
            visit(decode_revision::<ComponentLayer>(row.value())?)
        })
    }

    /// Visit the shown, published components whose id starts with `prefix`, in the order of their
    /// ids, until `visit` breaks. `prefix` begins with that of one connector.
    pub fn members(
        &self,
        prefix: &str,
        mut visit: impl FnMut(AgentComponentEntry) -> Result<ControlFlow<()>, String>,
    ) -> Result<(), String> {
        if !PackVisibility::default().visible(prefix, |connector| self.pack_head(connector))? {
            return Ok(());
        }
        self.heads(prefix, None, |entry| match entry.lifecycle {
            AgentLibraryLifecycle::Published => visit(entry),
            _ => Ok(ControlFlow::Continue(())),
        })
    }

    /// How many shown, published components have an id that starts with `prefix`.
    pub fn count(&self, prefix: &str) -> Result<u64, String> {
        let mut count = 0;
        self.members(prefix, |_| {
            count += 1;
            Ok(ControlFlow::Continue(()))
        })?;
        Ok(count)
    }

    /// Visit the published templates whose id starts with `prefix`, in the order of their ids,
    /// until `visit` breaks. The template of a pack is shown while the pack is.
    pub fn templates(
        &self,
        prefix: &str,
        mut visit: impl FnMut(AgentTemplateEntry) -> ControlFlow<()>,
    ) -> Result<(), String> {
        let (heads, revisions) = &self.templates;
        let mut visibility = PackVisibility::default();
        scan_tenant_heads(heads, &self.tenant_id, prefix, |template_id, revision| {
            if !template_id.starts_with(prefix) {
                return Ok(ControlFlow::Break(()));
            }
            let row = head_revision_row(revisions, &self.tenant_id, template_id, revision)?;
            let entry = decode_revision::<TemplateLayer>(row.value())?;
            let shown = match &entry.origin {
                TemplateOrigin::Request => true,
                TemplateOrigin::PackPrompt { connector, .. } => {
                    let member = format!("{PACK_COMPONENT_ID_PREFIX}{connector}/");
                    visibility.visible(&member, |c| self.pack_head(c))?
                }
            };
            if entry.lifecycle != AgentLibraryLifecycle::Published || !shown {
                return Ok(ControlFlow::Continue(()));
            }
            Ok(visit(entry))
        })
    }

    /// Where the body of `entry` is stored.
    pub fn body(&self, entry: &AgentComponentEntry) -> Result<ConnectorPackBodyHolderRow, String> {
        let missing = || "COMPONENT_BODY_UNAVAILABLE: revision has no body holder".to_string();
        let digest = entry.content_digest.strip_prefix("sha256:");
        let key = (
            self.tenant_id.as_str(),
            digest.ok_or_else(missing)?,
            entry.component_id.as_str(),
            entry.entry_revision,
        );
        let holder = self.holders.get(key).map_err(|error| error.to_string())?;
        decode_stored(
            holder.ok_or_else(missing)?.value(),
            "connector pack body holder",
        )
    }
}
