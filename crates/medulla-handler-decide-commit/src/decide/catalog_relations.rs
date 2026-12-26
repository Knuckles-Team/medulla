//! The connector catalog as SQL relations (MEDULLA-TYPED-PACKS-R106.17).
//!
//! Nothing is copied: a statement that names a relation reads the records of its caller's tenant,
//! all at one state of the Agent Library, and only the columns it asks for. The schemas of a tool
//! stand in its stored body alone, so a body is read when a statement asks for one of them.

use std::ops::ControlFlow;
use std::sync::{Arc, Mutex};

use medulla_agent_types::agent_component::{
    AgentComponentEntry, AgentComponentFacts, ComponentDependency,
};
use medulla_agent_types::agent_template::{AgentTemplateEntry, TemplateBlock, TemplateOrigin};
use medulla_catalog_types::connector_pack::annotations::ENTRY_ORIGIN_ATTRIBUTE;
use medulla_catalog_types::connector_pack::ids::unescape_pack_name;
use medulla_catalog_types::connector_pack::PACK_COMPONENT_ID_PREFIX;
use medulla_persistence_records::agent_library::{shared_agent_library, AgentLibraryStore};
use medulla_persistence_records::catalog_snapshot::CatalogSnapshot;
use medulla_protocol_value_rules::change_envelope::material::shown_address;
use medulla_server_request_context::carrier::CarrierAuthority;
use medulla_tables::schema::{Cell, Column, ColumnType, TableSchema};
use medulla_tables::system_relation::{SystemRelations, SystemScan};

/// The refusal of a caller who may not read the catalog. It is the same for every relation and
/// says nothing of what they hold.
const DENIED: &str =
    "ACCESS_DENIED: the relations of the connector catalog need agent:component-read";

type Columns = &'static [(&'static str, ColumnType, bool)];

const TEXT: ColumnType = ColumnType::Text;
const BOOL: ColumnType = ColumnType::Bool;
const NUMBER: ColumnType = ColumnType::BigInt;
const JSON: ColumnType = ColumnType::Json;

const CONNECTORS: Columns = &[
    ("connector", TEXT, false),
    ("package_version", TEXT, false),
    ("contract_version", TEXT, true),
    ("pack_digest", TEXT, false),
    ("ready", BOOL, false),
    ("committed_at_ms", NUMBER, false),
    ("tools", NUMBER, true),
    ("prompts", NUMBER, true),
    ("resources", NUMBER, true),
    ("skills", NUMBER, true),
];

/// What every member of a pack has. `connector` and `name` come first in every relation of them.
const MEMBER: [(&str, ColumnType, bool); 7] = [
    ("connector", TEXT, false),
    ("name", TEXT, false),
    ("description", TEXT, false),
    ("component_id", TEXT, false),
    ("version", TEXT, false),
    ("origin", TEXT, false),
    ("updated_at_ms", NUMBER, false),
];

const TOOLS: &[(&str, ColumnType, bool)] = &[
    ("effect", TEXT, true),
    ("read_only", BOOL, true),
    ("destructive", BOOL, true),
    ("idempotent", BOOL, true),
    ("open_world", BOOL, true),
    ("required_scopes", JSON, true),
    ("schema_tokens", NUMBER, true),
    ("cost", JSON, true),
    ("side_effects", TEXT, true),
    ("requires_capabilities", JSON, true),
    ("input_schema", JSON, true),
    ("output_schema", JSON, true),
];
const PROMPTS: &[(&str, ColumnType, bool)] = &[("arguments", NUMBER, true)];
const RESOURCES: &[(&str, ColumnType, bool)] = &[("uri", TEXT, true), ("media_type", TEXT, true)];
const SKILLS: &[(&str, ColumnType, bool)] = &[
    ("skill_type", TEXT, true),
    ("domain", TEXT, true),
    ("tags", JSON, false),
];

const TEMPLATES: Columns = &[
    ("template_id", TEXT, false),
    ("connector", TEXT, true),
    ("prompt", TEXT, true),
    ("title", TEXT, true),
    ("goal", TEXT, true),
    ("role", TEXT, false),
    ("version", TEXT, false),
    ("startable", BOOL, false),
    ("reason", TEXT, true),
    ("tools", NUMBER, false),
    ("skills", NUMBER, false),
    ("updated_at_ms", NUMBER, false),
];
const TEMPLATE_TOOLS: Columns = &[
    ("template_id", TEXT, false),
    ("connector", TEXT, true),
    ("tool", TEXT, false),
    ("component_id", TEXT, false),
];

/// The relations of pack members, with the kind in the id of a component and the columns of its
/// own.
const MEMBERS: [(&str, &str, Columns); 4] = [
    ("connector_tools", "tool", TOOLS),
    ("connector_prompts", "prompt", PROMPTS),
    ("connector_resources", "resource", RESOURCES),
    ("connector_skills", "skill", SKILLS),
];

fn table(
    name: &str,
    columns: impl Iterator<Item = (&'static str, ColumnType, bool)>,
) -> TableSchema {
    let columns = columns.map(|(name, kind, nullable)| Column::new(name, kind, nullable, false));
    TableSchema::new(name, columns.collect())
}

/// The connector catalog of one caller.
pub(super) struct CatalogRelations {
    store: Arc<AgentLibraryStore>,
    tenant_id: String,
    allowed: bool,
    #[cfg(feature = "blob")]
    blobs: Option<Arc<medulla_server_blob::blob::BlobCursors>>,
    /// The state every scan of the statement reads, opened by the first of them.
    opened: Mutex<Option<Arc<CatalogSnapshot>>>,
}

impl std::fmt::Debug for CatalogRelations {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CatalogRelations").finish_non_exhaustive()
    }
}

/// The catalog relations of the caller; none while the library cannot be opened.
pub(super) async fn served(
    state: &medulla_handler_decide_ladder::decide::SharedState,
    authority: &CarrierAuthority,
) -> Option<Arc<dyn SystemRelations>> {
    let store = shared_agent_library(state).await;
    let store = store.inspect_err(|error| tracing::warn!(%error, "catalog relations unavailable"));
    Some(Arc::new(CatalogRelations {
        store: store.ok()?,
        tenant_id: authority.log_owner().0.to_string(),
        allowed: authority.reads_agent_components(),
        #[cfg(feature = "blob")]
        blobs: {
            use medulla_server_blob::blob::BlobStateExt;
            state.read().await.blob_cursors().cloned()
        },
        opened: Mutex::new(None),
    }))
}

impl SystemRelations for CatalogRelations {
    fn schemas(&self) -> Vec<TableSchema> {
        let members = MEMBERS.iter().map(|(name, _, own)| {
            let own = own.iter().copied();
            table(name, MEMBER.into_iter().chain(own))
        });
        let others = [
            ("connectors", CONNECTORS),
            ("agent_templates", TEMPLATES),
            ("agent_template_tools", TEMPLATE_TOOLS),
        ];
        let others = others.map(|(name, columns)| table(name, columns.iter().copied()));
        others.into_iter().chain(members).collect()
    }

    fn admit(&self) -> Result<(), String> {
        match self.allowed {
            true => Ok(()),
            false => Err(DENIED.to_string()),
        }
    }

    fn scan(&self, relation: &str, scan: &SystemScan) -> Result<Vec<Vec<Cell>>, String> {
        self.admit()?;
        let snapshot = self.snapshot()?;
        match relation {
            "connectors" => connectors(&snapshot, scan),
            "agent_templates" => templates(&snapshot, scan, |entry, rows| {
                rows.push(template_row(&entry));
            }),
            "agent_template_tools" => templates(&snapshot, scan, template_tool_rows),
            _ => {
                let member = MEMBERS.iter().find(|(name, _, _)| *name == relation);
                let (_, kind, _) = member.ok_or_else(|| format!("no relation '{relation}'"))?;
                self.members(&snapshot, kind, scan)
            }
        }
    }
}

impl CatalogRelations {
    fn snapshot(&self) -> Result<Arc<CatalogSnapshot>, String> {
        let mut opened = self.opened.lock().map_err(|error| error.to_string())?;
        if let Some(snapshot) = opened.as_ref() {
            return Ok(Arc::clone(snapshot));
        }
        let snapshot = Arc::new(self.store.catalog_snapshot(&self.tenant_id)?);
        *opened = Some(Arc::clone(&snapshot));
        Ok(snapshot)
    }

    fn members(
        &self,
        snapshot: &CatalogSnapshot,
        kind: &str,
        scan: &SystemScan,
    ) -> Result<Vec<Vec<Cell>>, String> {
        let mut rows = Vec::new();
        for connector in asked_connectors(snapshot, scan.equal_to(0))? {
            let prefix = format!("{PACK_COMPONENT_ID_PREFIX}{connector}/{kind}/");
            snapshot.members(&prefix, |entry| {
                let name = unescape_pack_name(&entry.component_id[prefix.len()..])?;
                rows.push(self.member_row(snapshot, &connector, name, kind, entry, scan)?);
                Ok(on_until(&rows, scan))
            })?;
            if on_until(&rows, scan).is_break() {
                break;
            }
        }
        Ok(rows)
    }

    fn member_row(
        &self,
        snapshot: &CatalogSnapshot,
        connector: &str,
        name: String,
        kind: &str,
        entry: AgentComponentEntry,
        scan: &SystemScan,
    ) -> Result<Vec<Cell>, String> {
        let attribute = |key: &str| optional(entry.attributes.get(key).cloned());
        let origin = entry.attributes.get(ENTRY_ORIGIN_ATTRIBUTE).cloned();
        let own = match kind {
            "tool" => self.tool_cells(snapshot, &entry, scan)?,
            "prompt" => {
                let key =
                    medulla_catalog_types::connector_pack::annotations::PROMPT_ARGUMENTS_ATTRIBUTE;
                let count = entry.attributes.get(key).and_then(|n| n.parse().ok());
                vec![count.map_or(Cell::Null, Cell::Int)]
            }
            "resource" => {
                // The address of a server can name its user and hold a secret in its query.
                let uri = entry.attributes.get("mcp.uri");
                let uri = uri.map(|uri| shown_address(uri));
                vec![optional(uri), attribute("mcp.media_type")]
            }
            _ => {
                let tags = entry.attributes.get("skill.tags");
                let tags: Vec<&str> = tags.map_or(Vec::new(), |tags| tags.split(',').collect());
                vec![
                    attribute("skill.type"),
                    attribute("skill.domain"),
                    Cell::Json(serde_json::json!(tags)),
                ]
            }
        };
        let mut row = vec![
            Cell::Text(connector.to_string()),
            Cell::Text(shown_address(&name)),
            Cell::Text(shown_address(&entry.summary)),
            Cell::Text(entry.component_id),
            Cell::Text(entry.version),
            Cell::Text(origin.unwrap_or_else(|| "stated".to_string())),
            number(entry.updated_at_ms),
        ];
        row.extend(own);
        Ok(row)
    }

    fn tool_cells(
        &self,
        snapshot: &CatalogSnapshot,
        entry: &AgentComponentEntry,
        scan: &SystemScan,
    ) -> Result<Vec<Cell>, String> {
        let AgentComponentFacts::Tool {
            effect,
            read_only_hint,
            destructive_hint,
            idempotent_hint,
            open_world_hint,
            required_scopes,
            schema_tokens,
            cost,
            side_effects,
            ..
        } = &entry.facts
        else {
            return Ok(vec![Cell::Null; TOOLS.len()]);
        };
        let hint = |hint: &Option<bool>| hint.map_or(Cell::Null, Cell::Bool);
        let effect = serde_json::to_value(effect).map_err(|error| error.to_string())?;
        let stated = serde_json::to_value(side_effects).map_err(|error| error.to_string())?;
        let cost = cost.as_ref().map(|cost| &cost.declared);
        let cost = cost.map(serde_json::to_value).transpose();
        let mut needs = entry.required_capabilities.clone();
        needs.extend_from_slice(&entry.declared_required_capabilities);
        needs.sort_unstable();
        let mut cells = vec![
            optional(effect.as_str().map(str::to_string)),
            hint(read_only_hint),
            hint(destructive_hint),
            hint(idempotent_hint),
            hint(open_world_hint),
            Cell::Json(serde_json::json!(required_scopes)),
            schema_tokens.map_or(Cell::Null, |tokens| Cell::Int(tokens.into())),
            cost.map_err(|error| error.to_string())?
                .map_or(Cell::Null, Cell::Json),
            optional(stated.as_str().map(str::to_string)),
            if needs.is_empty() {
                Cell::Null
            } else {
                Cell::Json(serde_json::json!(needs))
            },
        ];
        let first = MEMBER.len() + cells.len();
        let asked = [scan.wants(first), scan.wants(first + 1)];
        let mut body = match asked {
            [false, false] => serde_json::Value::Null,
            _ => self.body(snapshot, entry)?,
        };
        for (asked, key) in asked.into_iter().zip(["input_schema", "output_schema"]) {
            let schema = body.get_mut(key).map(serde_json::Value::take);
            let schema = schema.filter(|schema| asked && !schema.is_null());
            cells.push(schema.map_or(Cell::Null, Cell::Json));
        }
        Ok(cells)
    }

    /// The stored definition of a tool.
    #[cfg(feature = "blob")]
    fn body(
        &self,
        snapshot: &CatalogSnapshot,
        entry: &AgentComponentEntry,
    ) -> Result<serde_json::Value, String> {
        let blobs = self.blobs.as_ref();
        let blobs = blobs.ok_or("COMPONENT_BODY_UNAVAILABLE: no body store is open")?;
        let holder = snapshot.body(entry)?;
        let digest = entry.content_digest.trim_start_matches("sha256:");
        let bytes = medulla_server_blob::blob::engine_bodies::read_engine_body(
            blobs.store.as_ref(),
            &self.tenant_id,
            &holder.engine_manifest_digest,
            medulla_method_contract::contract::Digest256::parse(digest)?,
            holder.length,
        )?;
        serde_json::from_slice(&bytes)
            .map_err(|error| format!("the body of '{}': {error}", entry.component_id))
    }

    #[cfg(not(feature = "blob"))]
    fn body(
        &self,
        _snapshot: &CatalogSnapshot,
        _entry: &AgentComponentEntry,
    ) -> Result<serde_json::Value, String> {
        Err("COMPONENT_BODY_UNAVAILABLE: this build stores no bodies".to_string())
    }
}

fn optional(text: Option<String>) -> Cell {
    text.map_or(Cell::Null, Cell::Text)
}

fn number(value: u64) -> Cell {
    Cell::Int(i64::try_from(value).unwrap_or(i64::MAX))
}

fn on_until(rows: &[Vec<Cell>], scan: &SystemScan) -> ControlFlow<()> {
    match scan.limit {
        Some(limit) if rows.len() >= limit => ControlFlow::Break(()),
        _ => ControlFlow::Continue(()),
    }
}

fn asked_connectors(
    snapshot: &CatalogSnapshot,
    asked: Option<&str>,
) -> Result<Vec<String>, String> {
    match asked {
        Some(connector) => Ok(vec![connector.to_string()]),
        None => snapshot.connectors(),
    }
}

/// One row for each connector whose head can be read. While its members are not shown, the row
/// says that it is not ready, and nothing of how many there are.
fn connectors(snapshot: &CatalogSnapshot, scan: &SystemScan) -> Result<Vec<Vec<Cell>>, String> {
    let mut rows = Vec::new();
    for connector in asked_connectors(snapshot, scan.equal_to(0))? {
        let Some((held, ready)) = snapshot.head(&connector)? else {
            continue;
        };
        let head = held.head;
        let mut row = vec![
            Cell::Text(connector.clone()),
            Cell::Text(head.server_package_version),
            optional(head.server_contract_version),
            Cell::Text(head.pack_digest.to_hex()),
            Cell::Bool(ready),
            number(head.committed_at_ms),
        ];
        for (_, kind, _) in MEMBERS {
            let asked = ready && scan.wants(row.len());
            let prefix = format!("{PACK_COMPONENT_ID_PREFIX}{connector}/{kind}/");
            row.push(match asked {
                true => number(snapshot.count(&prefix)?),
                false => Cell::Null,
            });
        }
        rows.push(row);
        if on_until(&rows, scan).is_break() {
            break;
        }
    }
    Ok(rows)
}

/// Both relations of templates have the id first and the connector second.
fn templates(
    snapshot: &CatalogSnapshot,
    scan: &SystemScan,
    mut add: impl FnMut(AgentTemplateEntry, &mut Vec<Vec<Cell>>),
) -> Result<Vec<Vec<Cell>>, String> {
    let of_connector = scan.equal_to(1).map(|connector| format!("{connector}/"));
    let prefix = scan.equal_to(0).map(str::to_string).or(of_connector);
    let mut rows = Vec::new();
    snapshot.templates(prefix.as_deref().unwrap_or_default(), |entry| {
        add(entry, &mut rows);
        on_until(&rows, scan)
    })?;
    Ok(rows)
}

fn origin(entry: &AgentTemplateEntry) -> (Option<String>, Option<String>) {
    match &entry.origin {
        TemplateOrigin::PackPrompt { connector, prompt } => {
            (Some(connector.clone()), Some(prompt.clone()))
        }
        TemplateOrigin::Request => (None, None),
    }
}

fn template_row(entry: &AgentTemplateEntry) -> Vec<Cell> {
    let (connector, prompt) = origin(entry);
    let base = &entry.base;
    let count = |pins: &[ComponentDependency]| Cell::Int(pins.len() as i64);
    vec![
        Cell::Text(entry.template_id.clone()),
        optional(connector),
        optional(prompt),
        optional(entry.title.clone()),
        optional(entry.goal.clone()),
        Cell::Text(base.role.clone()),
        Cell::Text(entry.version.clone()),
        Cell::Bool(entry.blocked.is_none()),
        optional(entry.blocked.map(TemplateBlock::as_str).map(str::to_string)),
        count(&base.tools),
        count(&base.skills),
        number(entry.updated_at_ms),
    ]
}

/// One row for each tool the template pins, by the name the tool has in `connector_tools`.
fn template_tool_rows(entry: AgentTemplateEntry, rows: &mut Vec<Vec<Cell>>) {
    let (connector, _) = origin(&entry);
    for tool in &entry.base.tools {
        let last = tool.component_id.rsplit('/').next().unwrap_or_default();
        let name = unescape_pack_name(last).unwrap_or_else(|_| tool.component_id.clone());
        rows.push(vec![
            Cell::Text(entry.template_id.clone()),
            optional(connector.clone()),
            Cell::Text(name),
            Cell::Text(tool.component_id.clone()),
        ]);
    }
}
