//! The batch-aware pin resolver of a pack commit (PA2, pack design §3.4).
//!
//! Planning resolved every intra-pack reference against a snapshot. Inside the
//! one Agent Library write, every pin a written revision carries is resolved
//! AGAIN: first against the revisions staged in this very batch, then against
//! the committed tables. A pin that names neither -- a sibling withdrawn or
//! retired by someone else since planning, or revised underneath it -- aborts
//! the whole write as `PACK_PLAN_STALE`. Staged rows are consulted directly
//! rather than read back, so nothing relies on read-your-writes inside the
//! owner window.

use std::collections::BTreeSet;

use medulla_agent_types::agent_library::AgentLibraryLifecycle;
use redb::ReadableTable;

use super::commit::{ConnectorPackComponentCommit, ConnectorPackTemplateCommit};
use medulla_agent_types::agent_component::ComponentDependency;
use medulla_persistence_records::connector_pack_rows::admitted::PackOwnerWrite;

/// Resolve every pin of every revision this batch writes.
pub(super) fn resolve_pack_pins_in_write(
    write: &PackOwnerWrite<'_>,
    tenant_id: &str,
    components: &[ConnectorPackComponentCommit],
    templates: &[ConnectorPackTemplateCommit],
) -> Result<(), String> {
    let mut resolved: BTreeSet<(&str, &str)> = components
        .iter()
        .map(|component| {
            (
                component.entry.component_id.as_str(),
                component.entry.definition_digest.as_str(),
            )
        })
        .collect();
    let heads = write.open_table(medulla_storage::AGENT_COMPONENT_HEADS)?;
    let revisions = write.open_table(medulla_storage::AGENT_COMPONENT_REVISIONS)?;
    let published = |lifecycle| lifecycle == AgentLibraryLifecycle::Published;
    let drafts: Vec<_> = components
        .iter()
        .filter(|component| published(component.entry.lifecycle))
        .map(|component| component.entry.as_draft())
        .collect();
    let mut pinned: Vec<(&str, Vec<&ComponentDependency>)> = drafts
        .iter()
        .map(|draft| (draft.component_id.as_str(), draft.pinned_components()))
        .collect();
    for template in templates {
        if published(template.entry.lifecycle) {
            let pins = template.entry.base.dependencies();
            pinned.push((template.entry.template_id.as_str(), pins));
        }
    }
    for (subject, pins) in pinned {
        for pin in pins {
            let key = (pin.component_id.as_str(), pin.definition_digest.as_str());
            // Each revision is read once, however many pin it.
            if !resolved.insert(key) {
                continue;
            }
            let head_revision = heads
                .get((tenant_id, key.0))
                .map_err(|error| error.to_string())?
                .map(|value| value.value())
                .ok_or_else(|| stale(subject, key.0))?;
            let head = revisions
                .get((tenant_id, key.0, head_revision))
                .map_err(|error| error.to_string())?
                .ok_or_else(|| "agent component head points to a missing revision".to_string())?;
            let head: medulla_agent_types::agent_component::AgentComponentEntry =
                medulla_connector_pack_records::connector_pack_rows::decode_stored(
                    head.value(),
                    "agent component",
                )?;
            if head.lifecycle != AgentLibraryLifecycle::Published || head.definition_digest != key.1
            {
                return Err(stale(subject, key.0));
            }
        }
    }
    Ok(())
}

fn stale(subject: &str, pinned: &str) -> String {
    format!(
        "PACK_PLAN_STALE: '{subject}' pins '{pinned}', which is no longer the published \
         revision the import was planned against"
    )
}
