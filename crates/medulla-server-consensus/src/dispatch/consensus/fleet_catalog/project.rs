//! The fleet catalog read projection: observations + overrides + published
//! connector-pack components -> typed rows, filtered, counted and cut into pages.
//!
//! Pure. Every input is already loaded and already visibility-checked; this
//! module only decides what each row SAYS and which page it lands on.

use std::collections::BTreeMap;
use std::ops::ControlFlow;

use medulla_agent_types::agent_library::AgentLibraryLifecycle;
use medulla_agent_types::{
    agent_component::AgentComponentEntry, agent_component::AgentComponentFacts,
    agent_component::AgentComponentKind, agent_component::ComponentProvenance,
};
use medulla_catalog_types::connector_pack::digest::entry_kind_token;
use medulla_catalog_types::connector_pack::ids::PACK_COMPONENT_ID_PREFIX;
use medulla_catalog_types::connector_pack::index::PackEntryKind;
use medulla_catalog_types::{
    fleet_catalog::FleetCatalogCursor, fleet_catalog::FleetCatalogKind,
    fleet_catalog::FleetCatalogListRequest, fleet_catalog::FleetCatalogPage,
    fleet_catalog::FleetCatalogRow, fleet_catalog::FleetComponentRef,
    fleet_catalog::FleetDiscoveryRow, fleet_catalog::FleetPromptRow,
    fleet_catalog::FleetResourceRow, fleet_catalog::FleetRowAcl, fleet_catalog::FleetRowSubject,
    fleet_catalog::FleetSkillRow, fleet_catalog::FleetToolRow, fleet_catalog::FleetVisibility,
    fleet_catalog::ResourceKind, fleet_catalog::SkillType, fleet_catalog::SkillTypeSource,
    fleet_catalog::ToolMode, fleet_catalog::FLEET_CATALOG_SCHEMA_VERSION,
};
use medulla_protocol_types_result_contract::result_contract::cluster::ServerDesiredState;
use medulla_types_contract::contract::{BoundedVec, Digest256, ResourceId};

use super::records::{discovery_record_id, DiscoveryBody, StoredRecord};
use super::rendered::render_skill_package;
use super::skill_read::SkillGraphRead;

const SNAPSHOT_DOMAIN: &[u8] = b"eg/fleet-catalog-snapshot/v2";
const CURSOR_STALE: &str =
    "FLEET_CURSOR_STALE: the fleet catalog snapshot changed; restart from the first page";
/// The attribute keys a connector pack records for facts that have no typed
/// field yet. The ONE place they are read.
const ATTR_URI: &str = "mcp.uri";
const ATTR_MEDIA_TYPE: &str = "mcp.media_type";
const ATTR_SKILL_TYPE: &str = "skill.type";
const ATTR_SKILL_DOMAIN: &str = "skill.domain";
const ATTR_SKILL_TAGS: &str = "skill.tags";
const ATTR_TOOL_MODE: &str = "sdk.tool_mode";

/// One observation the viewer may see, and how.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VisibleDiscovery {
    pub record: StoredRecord<DiscoveryBody>,
    pub visibility: FleetVisibility,
}

/// The observation a connector's content is visible through.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConnectorBinding {
    pub server_name: String,
    pub connector: ResourceId,
    pub visibility: FleetVisibility,
}

/// Registry and override state every content row consults.
pub struct ProjectionInputs<'a> {
    pub desired: &'a BTreeMap<String, ServerDesiredState>,
    pub skill_overrides: &'a BTreeMap<String, (SkillType, u64)>,
    /// The operator's live `enabled` toggles by component id, with the
    /// revision that set each.
    pub enabled_overrides: &'a BTreeMap<String, (bool, u64)>,
    /// What each listed skill's rendering reads, by component id, loaded for
    /// THIS read. A skill with no entry here renders as a missing body.
    pub skill_graph: &'a BTreeMap<String, SkillGraphRead>,
}

/// One binding per connector, through its WIDEST visible observation.
///
/// Tenant-wide observations sort before principal-scoped ones, so a connector
/// named by both is shown tenant-wide once, never twice.
pub fn connector_bindings(discoveries: &[VisibleDiscovery]) -> Vec<ConnectorBinding> {
    let rank = |discovery: &VisibleDiscovery| {
        (
            matches!(discovery.visibility, FleetVisibility::Principal { .. }),
            discovery.record.body.server_name.clone(),
            discovery.record.body.scope,
        )
    };
    let mut ordered: Vec<&VisibleDiscovery> = discoveries.iter().collect();
    ordered.sort_by_key(|left| rank(left));
    let mut bound: BTreeMap<&str, ConnectorBinding> = BTreeMap::new();
    for discovery in ordered {
        bound
            .entry(discovery.record.body.connector.as_str())
            .or_insert_with(|| ConnectorBinding {
                server_name: discovery.record.body.server_name.clone(),
                connector: discovery.record.body.connector.clone(),
                visibility: discovery.visibility.clone(),
            });
    }
    bound.into_values().collect()
}

/// The pack entry kind a content kind lists; `None` for discoveries.
fn pack_kind(kind: FleetCatalogKind) -> Option<PackEntryKind> {
    match kind {
        FleetCatalogKind::Discoveries => None,
        FleetCatalogKind::Tools => Some(PackEntryKind::Tool),
        FleetCatalogKind::Prompts => Some(PackEntryKind::Prompt),
        FleetCatalogKind::Resources => Some(PackEntryKind::Resource),
        FleetCatalogKind::Skills => Some(PackEntryKind::Skill),
    }
}

/// The component kind a content kind lists.
fn component_kind(kind: FleetCatalogKind) -> Option<AgentComponentKind> {
    match kind {
        FleetCatalogKind::Discoveries => None,
        FleetCatalogKind::Tools => Some(AgentComponentKind::Tool),
        FleetCatalogKind::Prompts => Some(AgentComponentKind::McpPrompt),
        FleetCatalogKind::Resources => Some(AgentComponentKind::McpResource),
        FleetCatalogKind::Skills => Some(AgentComponentKind::Skill),
    }
}

/// `mcp:<connector>/<kind token>/` -- the exact key prefix of one connector's
/// members of one kind. Exact because a pack-escaped name never contains `/`
/// and a bound connector never does either.
pub fn member_prefix(connector: &ResourceId, kind: FleetCatalogKind) -> Option<String> {
    pack_kind(kind).map(|pack_kind| {
        format!(
            "{PACK_COMPONENT_ID_PREFIX}{}/{}/",
            connector.as_str(),
            entry_kind_token(pack_kind)
        )
    })
}

/// Split a member id into `(connector, kind)`, or `None` for anything that is
/// not a fleet-listable pack member.
pub fn parse_member_id(component_id: &str) -> Option<(ResourceId, FleetCatalogKind)> {
    let rest = component_id.strip_prefix(PACK_COMPONENT_ID_PREFIX)?;
    let (connector, rest) = rest.split_once('/')?;
    let (token, name) = rest.split_once('/')?;
    if name.is_empty() || name.contains('/') {
        return None;
    }
    let kind = [
        FleetCatalogKind::Tools,
        FleetCatalogKind::Prompts,
        FleetCatalogKind::Resources,
        FleetCatalogKind::Skills,
    ]
    .into_iter()
    .find(|kind| pack_kind(*kind).map(entry_kind_token) == Some(token))?;
    Some((ResourceId::new(connector).ok()?, kind))
}

/// Reverse the pack's percent-escaping of an entry name.
fn unescape_pack_name(escaped: &str) -> Option<String> {
    let bytes = escaped.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%' {
            let hex = escaped.get(index + 1..index + 3)?;
            out.push(u8::from_str_radix(hex, 16).ok()?);
            index += 3;
        } else {
            out.push(bytes[index]);
            index += 1;
        }
    }
    String::from_utf8(out).ok()
}

/// The name the server itself uses: the provenance's upstream name when the
/// record carries one, otherwise the unescaped last segment of its id.
fn component_name(entry: &AgentComponentEntry) -> String {
    if let ComponentProvenance::McpServer { upstream_name, .. } = &entry.provenance {
        return upstream_name.clone();
    }
    let escaped = entry.component_id.rsplit('/').next().unwrap_or_default();
    unescape_pack_name(escaped).unwrap_or_else(|| escaped.to_string())
}

fn attribute<'a>(entry: &'a AgentComponentEntry, key: &str) -> Option<&'a str> {
    entry.attributes.get(key).map(String::as_str)
}

pub fn discovery_row(discovery: &VisibleDiscovery) -> FleetCatalogRow {
    let record = &discovery.record;
    FleetCatalogRow::Discovery {
        row: FleetDiscoveryRow {
            id: discovery_record_id(&record.body.server_name, &record.body.scope),
            server_name: record.body.server_name.clone(),
            scope: record.body.scope,
            connector: record.body.connector.clone(),
            outcome: record.body.outcome.clone(),
            counts: record.body.counts,
            observed_at_ms: record.meta.written_at_ms,
            revision: record.meta.revision,
            acl: FleetRowAcl {
                tenant_id: record.meta.tenant_id.clone(),
                visibility: discovery.visibility.clone(),
                publisher: record.body.observer.clone(),
            },
        },
    }
}

fn component_ref(
    entry: &AgentComponentEntry,
    binding: &ConnectorBinding,
    inputs: &ProjectionInputs<'_>,
) -> FleetComponentRef {
    FleetComponentRef {
        id: entry.component_id.clone(),
        name: component_name(entry),
        description: entry.summary.clone(),
        server_name: binding.server_name.clone(),
        connector: binding.connector.clone(),
        // Effective: the server must not be disabled AND the operator's
        // toggle, when one is set, must not turn the component off.
        enabled: inputs.desired.get(&binding.server_name) != Some(&ServerDesiredState::Disabled)
            && inputs
                .enabled_overrides
                .get(&entry.component_id)
                .is_none_or(|(enabled, _)| *enabled),
        entry_revision: entry.entry_revision,
        definition_digest: entry.definition_digest.clone(),
        acl: FleetRowAcl {
            tenant_id: entry.tenant_id.clone(),
            visibility: binding.visibility.clone(),
            publisher: entry.actor_scope.clone(),
        },
    }
}

/// The row one published member shows, or `None` when the record is not a
/// currently-served member of `kind` (retired, withdrawn, another kind, or a
/// tool without tool facts).
pub fn component_row(
    kind: FleetCatalogKind,
    entry: &AgentComponentEntry,
    binding: &ConnectorBinding,
    inputs: &ProjectionInputs<'_>,
) -> Option<FleetCatalogRow> {
    if entry.lifecycle != AgentLibraryLifecycle::Published || component_kind(kind)? != entry.kind {
        return None;
    }
    let component = component_ref(entry, binding, inputs);
    let uri = attribute(entry, ATTR_URI).unwrap_or_default().to_string();
    match kind {
        FleetCatalogKind::Discoveries => None,
        FleetCatalogKind::Tools => tool_row(entry, component),
        FleetCatalogKind::Prompts => Some(FleetCatalogRow::Prompt {
            row: FleetPromptRow { component, uri },
        }),
        FleetCatalogKind::Resources => Some(FleetCatalogRow::Resource {
            row: FleetResourceRow {
                component,
                resource_kind: ResourceKind::from_uri(&uri),
                uri,
                media_type: attribute(entry, ATTR_MEDIA_TYPE).map(str::to_string),
            },
        }),
        FleetCatalogKind::Skills => Some(skill_row(entry, component, uri, inputs)),
    }
}

fn tool_row(entry: &AgentComponentEntry, component: FleetComponentRef) -> Option<FleetCatalogRow> {
    let AgentComponentFacts::Tool {
        effect,
        input_schema_digest,
        output_schema_digest,
        ..
    } = &entry.facts
    else {
        return None;
    };
    Some(FleetCatalogRow::Tool {
        row: FleetToolRow {
            component,
            input_schema_digest: input_schema_digest.clone(),
            output_schema_digest: output_schema_digest.clone(),
            effect: *effect,
            tool_mode: ToolMode::from_declared(attribute(entry, ATTR_TOOL_MODE)),
        },
    })
}

/// A skill's type: an operator override wins, then the skill's own
/// declaration, then the atomic default -- and the row says which decided it.
fn skill_row(
    entry: &AgentComponentEntry,
    component: FleetComponentRef,
    uri: String,
    inputs: &ProjectionInputs<'_>,
) -> FleetCatalogRow {
    let declared = attribute(entry, ATTR_SKILL_TYPE).and_then(SkillType::from_declared);
    let (skill_type, skill_type_source, override_revision) =
        match (inputs.skill_overrides.get(&entry.component_id), declared) {
            (Some((overridden, revision)), _) => {
                (*overridden, SkillTypeSource::Override, Some(*revision))
            }
            (None, Some(declared)) => (declared, SkillTypeSource::Declared, None),
            (None, None) => (SkillType::Skill, SkillTypeSource::Default, None),
        };
    // Rendered on every read from the graph content loaded for it; never cached.
    let absent;
    let graph = match inputs.skill_graph.get(&entry.component_id) {
        Some(graph) => graph,
        None => {
            absent = SkillGraphRead::without_body(entry);
            &absent
        }
    };
    let (package, package_refusal) = match render_skill_package(entry, &uri, graph) {
        Ok(package) => (Some(package), None),
        Err(refusal) => (None, Some(refusal.to_string())),
    };
    FleetCatalogRow::Skill {
        row: FleetSkillRow {
            component,
            uri,
            skill_type,
            classification: skill_type.label().to_string(),
            skill_type_source,
            override_revision,
            package,
            package_refusal,
            domain: attribute(entry, ATTR_SKILL_DOMAIN).map(str::to_string),
            tags: attribute(entry, ATTR_SKILL_TAGS)
                .map(|tags| tags.split(',').map(str::to_string).collect())
                .unwrap_or_default(),
        },
    }
}

fn matches_query(row: &FleetCatalogRow, needle: &str) -> bool {
    let haystacks: [&str; 3] = match row.subject() {
        FleetRowSubject::Component(component) => [
            &component.name,
            &component.server_name,
            &component.description,
        ],
        FleetRowSubject::Observation(discovery) => [&discovery.server_name, "", ""],
    };
    haystacks
        .iter()
        .any(|haystack| haystack.to_ascii_lowercase().contains(needle))
}

/// One page while the rows of its kind pass by in their order: it keeps the rows of the page and
/// lets the others go, so its size does not grow with the catalog.
pub struct PageCut<'a, T> {
    request: &'a FleetCatalogListRequest,
    needle: Option<String>,
    fence: Digest256,
    total: u64,
    held: Vec<(String, T)>,
    more: bool,
}

impl<'a, T> PageCut<'a, T> {
    /// Refuses the cursor of another state of the catalog.
    pub fn new(request: &'a FleetCatalogListRequest, fence: Digest256) -> Result<Self, String> {
        if matches!(&request.cursor, Some(cursor) if cursor.snapshot_digest != fence) {
            return Err(CURSOR_STALE.to_string());
        }
        let needle = request.query.as_deref().map(str::to_ascii_lowercase);
        Ok(Self {
            request,
            needle: needle.filter(|needle| !needle.is_empty()),
            fence,
            total: 0,
            held: Vec::new(),
            more: false,
        })
    }

    /// The row the page begins behind.
    pub fn after(&self) -> Option<&'a str> {
        let cursor = self.request.cursor.as_ref();
        cursor.map(|cursor| cursor.after_id.as_str())
    }

    /// Offer the next row, with what the page keeps of it. The first page goes through all rows,
    /// because it counts them; a later one ends as soon as it is full.
    pub fn offer(&mut self, row: &FleetCatalogRow, keep: impl FnOnce() -> T) -> ControlFlow<()> {
        if matches!(&self.needle, Some(needle) if !matches_query(row, needle)) {
            return ControlFlow::Continue(());
        }
        self.total += 1;
        if self.held.len() < self.request.page_limit() {
            self.held.push((row.key().1.to_string(), keep()));
            return ControlFlow::Continue(());
        }
        self.more = true;
        match self.request.cursor {
            Some(_) => ControlFlow::Break(()),
            None => ControlFlow::Continue(()),
        }
    }

    /// The page, and what it kept of its rows.
    pub fn finish(
        self,
        commons_revision: u64,
        observed_at_ms: u64,
    ) -> Result<(FleetCatalogPage, Vec<T>), String> {
        let total = match &self.request.cursor {
            Some(cursor) => cursor.total,
            None => u32::try_from(self.total).map_err(|error| error.to_string())?,
        };
        let last = self.held.last().filter(|_| self.more);
        let next_cursor = last.map(|(id, _)| FleetCatalogCursor {
            after_id: id.clone(),
            total,
            snapshot_digest: self.fence,
        });
        let page = FleetCatalogPage {
            schema_version: FLEET_CATALOG_SCHEMA_VERSION,
            kind: self.request.kind,
            rows: BoundedVec::default(),
            total,
            next_cursor,
            commons_revision,
            snapshot_digest: self.fence,
            observed_at_ms,
        };
        Ok((page, self.held.into_iter().map(|(_, kept)| kept).collect()))
    }
}

/// The digest that stands for one state of what a request lists. `shown` is everything the rows
/// are made of, except the members of a pack: the pack stands for them.
pub fn snapshot_fence<S: serde::Serialize>(
    request: &FleetCatalogListRequest,
    shown: &S,
) -> Result<Digest256, String> {
    let encoded = rmp_serde::to_vec_named(shown)
        .map_err(|error| format!("fleet catalog snapshot encoding failed: {error}"))?;
    Digest256::framed(
        SNAPSHOT_DOMAIN,
        &[
            &FLEET_CATALOG_SCHEMA_VERSION.to_be_bytes(),
            request.kind.as_str().as_bytes(),
            request.query.as_deref().unwrap_or_default().as_bytes(),
            encoded.as_slice(),
        ],
    )
}

#[cfg(test)]
#[path = "project_tests.rs"]
mod tests;
