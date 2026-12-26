//! Kind-aware resolution of component pins inside an admitted write.

use std::collections::{BTreeMap, BTreeSet};

use medulla_agent_types::agent_component::{
    AgentComponentEntry, AgentComponentFacts, AgentComponentKind, ComponentDependency,
};
use medulla_agent_types::agent_template::TemplateModelPin;

use super::super::agent_library::AgentLibraryStore;
use super::super::agent_pin_resolution::{HeadTable, RevisionTable};
use super::super::agent_revision::decode_revision;
use super::{
    AgentLibraryLifecycle, ComponentLayer, MAX_AGENT_COMPONENT_REVISIONS,
    MAX_COMPONENT_PIN_RESOLUTION_ROWS, MAX_RESOLVED_COMPONENT_PINS,
};
use medulla_connector_pack_records::connector_pack_rows::visibility::{
    PackVisibility, PACK_REVISION_NOT_VISIBLE,
};

/// The connector-pack heads, read to gate new pins on pack visibility.
type PackHeadTable<'a> =
    medulla_storage::OwnerReadTable<'a, (&'static str, &'static str), &'static [u8]>;

/// The components of pins that were resolved before the write began, each with the revision its
/// head was at. A revision never changes, so the write resolves again only what has another head
/// by then, and does not read thousands of revisions while every other writer waits.
#[derive(Default)]
pub struct SeenPins(BTreeMap<String, u64>);

impl SeenPins {
    /// Resolve `pins` as the store stands now. A pin that does not resolve is left out: the write
    /// refuses it as it is then. Work over the row bound is refused here, and never done again
    /// while the write holds every other writer back.
    pub(crate) fn of(
        store: &AgentLibraryStore,
        tenant_id: &str,
        subject: &str,
        pins: &[&ComponentDependency],
    ) -> Result<Self, String> {
        Self::after_rows(store, tenant_id, subject, pins, 0)
    }

    /// [`Self::of`] with `count` rows of the bound read already.
    fn after_rows(
        store: &AgentLibraryStore,
        tenant_id: &str,
        subject: &str,
        pins: &[&ComponentDependency],
        mut count: usize,
    ) -> Result<Self, String> {
        let distinct = distinct_component_pins(subject, pins)?;
        let read = store.read()?;
        let rows = ComponentRows {
            heads: read.open_owner_table(medulla_storage::AGENT_COMPONENT_HEADS)?,
            revisions: read.open_owner_table(medulla_storage::AGENT_COMPONENT_REVISIONS)?,
        };
        let mut seen: BTreeMap<String, u64> = BTreeMap::new();
        let mut unresolved = BTreeSet::new();
        for pin in distinct {
            match resolve_component_pin(&rows, tenant_id, subject, pin, &mut count) {
                Ok(head) => {
                    seen.insert(pin.0.to_string(), head);
                }
                Err(error) if count > MAX_COMPONENT_PIN_RESOLUTION_ROWS => return Err(error),
                Err(_) => {
                    unresolved.insert(pin.0);
                }
            }
        }
        // A component may be pinned at two revisions of which one does not resolve.
        seen.retain(|component, _| !unresolved.contains(component.as_str()));
        Ok(Self(seen))
    }
}

/// The component tables, in a write or in a read.
struct ComponentRows<H, R> {
    heads: H,
    revisions: R,
}

/// What resolving a pin reads.
trait ComponentSource {
    fn head(&self, tenant_id: &str, component_id: &str) -> Result<Option<u64>, String>;
    fn revision(
        &self,
        tenant_id: &str,
        component_id: &str,
        revision: u64,
    ) -> Result<Option<AgentComponentEntry>, String>;
    /// The revision that carries `definition_digest`, looked for from the first one on.
    fn with_digest(
        &self,
        pin: (&str, &str, &str),
        subject: &str,
        rows: &mut usize,
    ) -> Result<Option<AgentComponentEntry>, String>;
}

macro_rules! component_source {
    ($heads:ty, $revisions:ty, $range:ident, $start:expr) => {
        impl ComponentSource for ComponentRows<$heads, $revisions> {
            fn head(&self, tenant_id: &str, component_id: &str) -> Result<Option<u64>, String> {
                let head = self.heads.get((tenant_id, component_id));
                Ok(head
                    .map_err(|error| error.to_string())?
                    .map(|row| row.value()))
            }

            fn revision(
                &self,
                tenant_id: &str,
                component_id: &str,
                revision: u64,
            ) -> Result<Option<AgentComponentEntry>, String> {
                let row = self.revisions.get((tenant_id, component_id, revision));
                let row = row.map_err(|error| error.to_string())?;
                row.map(|row| decode_revision::<ComponentLayer>(row.value()))
                    .transpose()
            }

            fn with_digest(
                &self,
                (tenant_id, component_id, digest): (&str, &str, &str),
                subject: &str,
                rows: &mut usize,
            ) -> Result<Option<AgentComponentEntry>, String> {
                let found = self.revisions.$range($start((tenant_id, component_id, 0)));
                let found = found.map_err(|error| error.to_string())?;
                find_component_revision(found, (tenant_id, component_id, digest), subject, rows)
            }
        }
    };
}
component_source!(HeadTable<'_>, RevisionTable<'_>, range_from, |from| from);
component_source!(
    redb::ReadOnlyTable<(&'static str, &'static str), u64>,
    redb::ReadOnlyTable<(&'static str, &'static str, u64), &'static [u8]>,
    range,
    |from| from..
);

/// Resolve `pins` in the write that builds on them. A component whose head is where `seen` found
/// it is resolved already.
pub(super) fn resolve_component_pins_in_write(
    write: &medulla_transaction::AdmittedMutation<'_, medulla_storage::AgentLibraryOwner>,
    tenant_id: &str,
    subject: &str,
    pins: &[&ComponentDependency],
    seen: &SeenPins,
) -> Result<(), String> {
    let distinct = distinct_component_pins(subject, pins)?;
    let source = ComponentRows {
        heads: write.open_read_table(medulla_storage::AGENT_COMPONENT_HEADS)?,
        revisions: write.open_read_table(medulla_storage::AGENT_COMPONENT_REVISIONS)?,
    };
    let pack_heads = write.open_read_table(medulla_storage::CONNECTOR_PACK_HEADS)?;
    let mut rows = 0usize;
    let mut visibility = PackVisibility::default();
    for pin in distinct {
        require_visible_pack_component(&mut visibility, &pack_heads, tenant_id, subject, pin.0)?;
        if let Some(head) = seen.0.get(pin.0) {
            if source.head(tenant_id, pin.0)? == Some(*head) {
                continue;
            }
        }
        resolve_component_pin(&source, tenant_id, subject, pin, &mut rows)?;
    }
    Ok(())
}

/// Put the name of the published model profile `pin` pins into it.
pub(crate) fn name_model(
    write: &medulla_transaction::AdmittedMutation<'_, medulla_storage::AgentLibraryOwner>,
    tenant_id: &str,
    pin: &mut TemplateModelPin,
) -> Result<(), String> {
    let source = ComponentRows {
        heads: write.open_read_table(medulla_storage::AGENT_COMPONENT_HEADS)?,
        revisions: write.open_read_table(medulla_storage::AGENT_COMPONENT_REVISIONS)?,
    };
    name_model_of(&source, tenant_id, pin)
}

/// [`name_model`] outside of a write.
pub(crate) fn name_model_now(
    store: &AgentLibraryStore,
    tenant_id: &str,
    pin: &mut TemplateModelPin,
) -> Result<(), String> {
    let read = store.read()?;
    let source = ComponentRows {
        heads: read.open_owner_table(medulla_storage::AGENT_COMPONENT_HEADS)?,
        revisions: read.open_owner_table(medulla_storage::AGENT_COMPONENT_REVISIONS)?,
    };
    name_model_of(&source, tenant_id, pin)
}

fn name_model_of(
    source: &impl ComponentSource,
    tenant_id: &str,
    pin: &mut TemplateModelPin,
) -> Result<(), String> {
    const SUBJECT: &str = "agent template instance";
    let wanted = &pin.model_profile;
    let id = wanted.component_id.as_str();
    let found = (id, wanted.kind.as_str(), wanted.definition_digest.as_str());
    resolve_component_pin(source, tenant_id, SUBJECT, found, &mut 0)?;
    let key = (tenant_id, id, wanted.definition_digest.as_str());
    let profile = source.with_digest(key, SUBJECT, &mut 0)?;
    match profile.map(|profile| profile.facts) {
        Some(AgentComponentFacts::ModelProfile { model_identity, .. }) => {
            pin.model_identity = model_identity;
            Ok(())
        }
        _ => Err(format!("INVALID_ARGUMENT: component '{id}' names no model")),
    }
}

/// The prompt that frames an agent. A system prompt always may. The prompt of a connector may when
/// it came with a pack and takes no arguments, since nothing would fill them in
/// (MEDULLA-TYPED-PACKS-R106.14). That the pin exists and is published is asked with the others.
pub(crate) fn require_framing_prompt(
    write: &medulla_transaction::AdmittedMutation<'_, medulla_storage::AgentLibraryOwner>,
    tenant_id: &str,
    subject: &str,
    pin: &ComponentDependency,
) -> Result<(), String> {
    use medulla_catalog_types::connector_pack::annotations::PROMPT_ARGUMENTS_ATTRIBUTE;
    use medulla_catalog_types::connector_pack::PACK_COMPONENT_ID_PREFIX;
    if pin.kind != AgentComponentKind::McpPrompt {
        return Ok(());
    }
    let revisions = write.open_read_table(medulla_storage::AGENT_COMPONENT_REVISIONS)?;
    let (id, digest) = (pin.component_id.as_str(), pin.definition_digest.as_str());
    let of_a_pack = id.starts_with(PACK_COMPONENT_ID_PREFIX);
    let rows = revisions.range_from((tenant_id, id, 0))?;
    let found = find_component_revision(rows, (tenant_id, id, digest), subject, &mut 0)?;
    let arguments =
        found.and_then(|entry| entry.attributes.get(PROMPT_ARGUMENTS_ATTRIBUTE).cloned());
    if of_a_pack && arguments.as_deref() == Some("0") {
        return Ok(());
    }
    Err(format!(
        "INVALID_ARGUMENT: {subject} pins prompt '{id}' as its system prompt: only a system prompt or the prompt of a \
         connector pack without arguments frames an agent"
    ))
}

/// A NEW pin on a pack component needs its connector's projection applied
/// (PB1 readiness gate); pins already recorded keep resolving.
fn require_visible_pack_component(
    visibility: &mut PackVisibility,
    pack_heads: &PackHeadTable<'_>,
    tenant_id: &str,
    subject: &str,
    component_id: &str,
) -> Result<(), String> {
    let visible = visibility.visible(component_id, |connector| {
        Ok(pack_heads
            .get((tenant_id, connector))?
            .map(|row| row.value().to_vec()))
    })?;
    if visible {
        return Ok(());
    }
    Err(format!(
        "{PACK_REVISION_NOT_VISIBLE}: {subject} pins component '{component_id}', whose \
         connector pack projection has not applied yet"
    ))
}

fn distinct_component_pins<'a>(
    subject: &str,
    pins: &[&'a ComponentDependency],
) -> Result<BTreeSet<(&'a str, &'a str, &'a str)>, String> {
    // Deduplicated: an agent that pins the same prompt component from two
    // slots should cost one lookup, not two, and the fan-out bound should
    // count what is actually resolved.
    let distinct = pins
        .iter()
        .map(|pin| {
            (
                pin.component_id.as_str(),
                pin.kind.as_str(),
                pin.definition_digest.as_str(),
            )
        })
        .collect::<BTreeSet<_>>();
    if distinct.len() > MAX_RESOLVED_COMPONENT_PINS {
        return Err(format!(
            "{subject} pins more than {MAX_RESOLVED_COMPONENT_PINS} distinct components"
        ));
    }
    Ok(distinct)
}

/// Resolve one pin; gives the revision the head of its component is at.
fn resolve_component_pin(
    source: &impl ComponentSource,
    tenant_id: &str,
    subject: &str,
    pin: (&str, &str, &str),
    rows: &mut usize,
) -> Result<u64, String> {
    let (component_id, kind, definition_digest) = pin;
    let Some(head_revision) = source.head(tenant_id, component_id)? else {
        return Err(format!(
            "{subject} pins component '{component_id}', which does not exist in this tenant"
        ));
    };
    *rows += 1;
    let head = source
        .revision(tenant_id, component_id, head_revision)?
        .ok_or_else(|| "agent component head points to a missing revision".to_string())?;
    match head.lifecycle {
        AgentLibraryLifecycle::Published => {}
        AgentLibraryLifecycle::Retired => {
            return Err(format!(
                "{subject} pins component '{component_id}', which is retired"
            ));
        }
        // Withdrawn from its connector's current pack: still resolvable for
        // records that already pin it, never eligible for a new one (D6).
        AgentLibraryLifecycle::Withdrawn => {
            return Err(format!(
                "COMPONENT_WITHDRAWN: {subject} pins component '{component_id}', which is \
                 withdrawn from its connector pack"
            ));
        }
    }
    // The HEAD first: the overwhelmingly common pin is the current revision,
    // and hitting it turns the whole resolution into one read. The fallback
    // scan reuses the table handle opened above because redb refuses a second
    // open of the same table while the first handle is alive.
    let resolved = if head.definition_digest == definition_digest {
        Some(head)
    } else {
        source.with_digest((tenant_id, component_id, definition_digest), subject, rows)?
    };
    let Some(resolved) = resolved else {
        return Err(format!(
            "{subject} pins a revision of component '{component_id}' that was never \
             published: no retained revision matches the pinned definition digest"
        ));
    };
    validate_component_pin(subject, tenant_id, component_id, kind, &resolved, *rows)?;
    Ok(head_revision)
}

fn find_component_revision(
    found: redb::Range<'_, (&'static str, &'static str, u64), &'static [u8]>,
    (tenant_id, component_id, definition_digest): (&str, &str, &str),
    subject: &str,
    rows: &mut usize,
) -> Result<Option<AgentComponentEntry>, String> {
    let mut scanned = 0usize;
    for row in found {
        let (key, value) = row.map_err(|error| error.to_string())?;
        let (row_tenant, row_component, _) = key.value();
        // `range_from` is open-ended, so the prefix has to be re-checked per
        // row or the scan would walk into the next component's revisions.
        if row_tenant != tenant_id || row_component != component_id {
            break;
        }
        scanned += 1;
        *rows += 1;
        if scanned > MAX_AGENT_COMPONENT_REVISIONS {
            return Err("agent component history exceeds its retained revision bound".to_string());
        }
        if *rows > MAX_COMPONENT_PIN_RESOLUTION_ROWS {
            return Err(format!(
                "{subject} reference resolution exceeds its \
                 {MAX_COMPONENT_PIN_RESOLUTION_ROWS}-row bound"
            ));
        }
        let entry = decode_revision::<ComponentLayer>(value.value())?;
        if entry.definition_digest == definition_digest {
            return Ok(Some(entry));
        }
    }
    Ok(None)
}

fn validate_component_pin(
    subject: &str,
    tenant_id: &str,
    component_id: &str,
    kind: &str,
    resolved: &medulla_agent_types::agent_component::AgentComponentEntry,
    rows: usize,
) -> Result<(), String> {
    // The scan is tenant-prefixed, but the row's own identity remains an
    // independent corruption check before the pin is admitted.
    if resolved.tenant_id != tenant_id {
        return Err(format!(
            "{subject} pins component '{component_id}', which belongs to another tenant"
        ));
    }
    if resolved.kind.as_str() != kind {
        return Err(format!(
            "{subject} pins component '{component_id}' as a {kind}, but it is a {}",
            resolved.kind.as_str()
        ));
    }
    if rows > MAX_COMPONENT_PIN_RESOLUTION_ROWS {
        return Err(format!(
            "{subject} reference resolution exceeds its {MAX_COMPONENT_PIN_RESOLUTION_ROWS}\
             -row bound"
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent_fixtures::open_agent_store;
    use medulla_connector_pack_records::connector_pack_rows::visibility::PACK_REVISION_NOT_VISIBLE;

    /// A look that is over its bound says so, and the write does not start it again.
    // spec: MEDULLA-TYPED-PACKS-R106.14
    #[test]
    fn a_look_over_its_bound_is_refused_before_the_write() {
        let (_dir, store) = open_agent_store();
        let kind = AgentComponentKind::Tool;
        let pin = super::super::seed_component_for_test(&store, "tenant-a", "tool:one", kind, 1);
        let look = |rows| SeenPins::after_rows(&store, "tenant-a", "test", &[&pin], rows);
        look(0).unwrap();
        let refused = look(MAX_COMPONENT_PIN_RESOLUTION_ROWS).err().unwrap();
        assert!(refused.contains("-row bound"), "{refused}");
    }

    /// A pack that is not visible when the write runs is refused, whatever the look had found.
    // spec: MEDULLA-TYPED-PACKS-R106.14
    #[test]
    fn a_pack_that_is_not_visible_at_the_write_is_refused_after_a_good_look() {
        let (_dir, store) = open_agent_store();
        let kind = AgentComponentKind::Tool;
        let id = "mcp:demo/tool/one";
        let pin = super::super::seed_component_for_test(&store, "tenant-a", id, kind, 1);
        let seen = SeenPins::of(&store, "tenant-a", "test", &[&pin]).unwrap();
        assert!(seen.0.contains_key(id));
        let owner = store.scope_handle("tenant-a").unwrap();
        let write = store.mutations.open_write(&owner).unwrap();
        let refused = resolve_component_pins_in_write(&write, "tenant-a", "test", &[&pin], &seen)
            .unwrap_err();
        assert!(refused.starts_with(PACK_REVISION_NOT_VISIBLE), "{refused}");
    }
}
