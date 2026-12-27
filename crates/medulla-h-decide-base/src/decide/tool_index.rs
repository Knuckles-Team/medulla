//! The per-tenant tool relevance index (MEDULLA-DECISION-ENGINE-R134.110.7).
//!
//! The index holds the tenant's visible published `Tool` components as
//! [`IndexedTool`] values (pre-joined text, stored embedding, token cost) and
//! the role allowlists of its published `Toolset` components. It is derived
//! state: nothing in it is authoritative, a restart rebuilds it from the
//! Agent Library, and it lives in the store's derived slot beside the library
//! it was read from.
//!
//! The library generation is the sum of the head `entry_revision` of every
//! `Tool` and `Toolset` component of the tenant, whatever its lifecycle. A
//! publish adds a head or raises one revision and a retirement raises one, so
//! the sum only grows: that is the monotonic `index_revision`. A request reads
//! the heads alone. When none of them changed it reuses the cached index;
//! otherwise it reads the changed components, every other one keeps its cached
//! entry, and the word index is built again when a tool or toolset changed.
//! No number of tools refuses a request.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use medulla_agent_types::agent_component::{
    AgentComponentEntry, AgentComponentFacts, AgentComponentKind,
};
use medulla_agent_types::agent_library::AgentLibraryLifecycle;
use medulla_decision_statistical_types::decision::tool_set::ToolSet;
use medulla_decision_stats::decision::tool_relevance::{IndexedTool, ToolCatalog, UnpricedTool};
use medulla_decision_types::decision::tool_relevance::{
    ToolEntry, MAX_TOOL_CAPABILITIES, TOOL_RELEVANCE_SCHEMA_VERSION,
};
use medulla_persistence_records::agent_library::AgentLibraryStore;
use medulla_persistence_records::fleet_components::ComponentHead;
use medulla_types_contract::contract::BoundedVec;
use parking_lot::Mutex;
use sha2::{Digest, Sha256};

/// The store slot the cache lives in.
const SLOT: &str = "decide.tool_index";
/// The attribute a tool publisher stores its Q32 embedding in, as
/// comma-separated integers. Attributes are the documented extension point of
/// a component entry, so no new stored field exists.
pub(super) const EMBEDDING_ATTRIBUTE: &str = "embedding_q32";
/// The attribute naming the tool as the caller knows it (default: the id).
pub(super) const NAME_ATTRIBUTE: &str = "name";
/// The attribute naming the server that serves the tool when no `Toolset` or
/// `McpServer` dependency does.
pub(super) const SERVER_ATTRIBUTE: &str = "server_id";
/// The attribute in which a pack import names the connector.
const CONNECTOR_ATTRIBUTE: &str = "pack.connector";

/// One tenant's index at one library generation.
#[derive(Debug)]
pub struct ToolIndex {
    /// The monotonic library generation the index was built from.
    pub generation: u64,
    /// Visible published tools with their word index.
    pub catalog: Arc<ToolCatalog>,
    /// Published toolsets: toolset id to the tool ids it allows, sorted.
    pub roles: Arc<BTreeMap<String, Arc<Vec<String>>>>,
    /// SHA-256 over the sorted `(tool_id, definition digest)` pairs, 64
    /// lowercase hex characters.
    pub catalog_digest: String,
    /// The per-component state the next rebuild diffs against.
    seen: Vec<Seen>,
    /// The numbers told with an answer, per set that was asked for. They are of this index alone,
    /// so a change of the library makes them anew, and a set in which a rule leaves out a
    /// connector is another set.
    told: Mutex<BTreeMap<ToolSet, Arc<CatalogNumbers>>>,
}

/// Most sets whose numbers one index keeps.
const MAX_TOLD_SETS: usize = 256;

/// What an answer tells of the catalog it was read from. Both numbers are made of the tools the
/// question may see, so nothing outside changes them (MEDULLA-DECISION-ENGINE-R134.110.10).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CatalogNumbers {
    /// It grows with each change of a tool in the set, its retirement included.
    pub revision: u64,
    /// SHA-256 over the sorted `(tool_id, definition digest)` pairs, 64 lowercase hex characters.
    pub digest: String,
}

/// What the index keeps of one component, whatever its kind.
#[derive(Debug, Clone)]
struct Seen {
    head: ComponentHead,
    definition_digest: String,
    held: Held,
}

#[derive(Debug, Clone)]
enum Held {
    /// A published tool that can be budgeted.
    Tool(Arc<IndexedTool>),
    /// A published tool of unknown cost: no budget can count it, so an answer names it as left
    /// out.
    Unpriced(UnpricedTool),
    /// A published toolset: the tool ids it allows, sorted.
    Role(Arc<Vec<String>>),
    /// A tool or toolset that is retired, with the connector of the tool: it counts for the
    /// revision alone.
    Counted(String),
    /// Any other kind.
    Other,
}

impl ToolIndex {
    /// The numbers of the tools in `set`. The first question of a set walks the tools; every other
    /// one reads what is kept until a component of the tenant changes.
    pub fn numbers(&self, set: &ToolSet) -> Arc<CatalogNumbers> {
        if set.is_whole() {
            return Arc::new(CatalogNumbers {
                revision: self.generation,
                digest: self.catalog_digest.clone(),
            });
        }
        if let Some(numbers) = self.told.lock().get(set) {
            return Arc::clone(numbers);
        }
        let numbers = Arc::new(self.count(set));
        let mut told = self.told.lock();
        if told.len() >= MAX_TOLD_SETS {
            told.clear();
        }
        told.insert(set.clone(), Arc::clone(&numbers));
        numbers
    }

    fn count(&self, set: &ToolSet) -> CatalogNumbers {
        let mut revision = 0;
        let mut digest = Sha256::new();
        for component in self.seen.iter().filter(|component| component.head.visible) {
            let connector = match &component.held {
                Held::Tool(tool) => &tool.connector,
                Held::Unpriced(tool) => &tool.connector,
                Held::Counted(connector) => connector,
                Held::Role(_) | Held::Other => continue,
            };
            if !set.holds(&component.head.component_id, connector) {
                continue;
            }
            revision += component.head.revision;
            if matches!(component.held, Held::Tool(_)) {
                digest_tool(&mut digest, component);
            }
        }
        CatalogNumbers {
            revision,
            digest: hex_of(digest),
        }
    }

    /// The definition digest of the published component behind `tool_id`.
    pub fn definition_digest(&self, tool_id: &str) -> Option<&str> {
        seen_of(&self.seen, tool_id).map(|seen| seen.definition_digest.as_str())
    }
}

/// The per-tenant cache.
#[derive(Default)]
pub struct ToolIndexCache {
    tenants: Mutex<BTreeMap<String, Arc<ToolIndex>>>,
    rebuilds: AtomicU64,
}

impl ToolIndexCache {
    /// The cache beside `store`.
    pub fn of(store: &AgentLibraryStore) -> Arc<Self> {
        store.derived_slot::<Self>(SLOT)
    }

    /// How many times an index was rebuilt (a hit does not count).
    #[cfg(any(test, feature = "test-support"))]
    pub fn rebuilds(&self) -> u64 {
        self.rebuilds.load(Ordering::Relaxed)
    }

    /// The tenant's index at the current library generation.
    pub fn get(
        &self,
        store: &AgentLibraryStore,
        tenant_id: &str,
    ) -> Result<Arc<ToolIndex>, String> {
        let heads = store.component_heads(tenant_id)?;
        let cached = self.tenants.lock().get(tenant_id).cloned();
        if let Some(index) = cached.as_ref().filter(|index| index.holds(&heads)) {
            return Ok(Arc::clone(index));
        }
        let previous = cached.as_deref().map_or(&[][..], |index| &index.seen);
        let seen = read(store, tenant_id, heads, previous)?;
        let index = match cached.as_deref() {
            // A component that is neither a tool nor a toolset came or changed.
            Some(index) if counted(&index.seen).eq(counted(&seen)) => index.with(seen),
            _ => {
                self.rebuilds.fetch_add(1, Ordering::Relaxed);
                build(seen)
            }
        };
        let index = Arc::new(index);
        self.tenants
            .lock()
            .insert(tenant_id.to_string(), Arc::clone(&index));
        Ok(index)
    }
}

impl ToolIndex {
    /// Whether the index was made of exactly these heads.
    fn holds(&self, heads: &[ComponentHead]) -> bool {
        self.seen.iter().map(|seen| &seen.head).eq(heads)
    }

    /// The same index, made of `seen`.
    fn with(&self, seen: Vec<Seen>) -> Self {
        Self {
            generation: self.generation,
            catalog: Arc::clone(&self.catalog),
            roles: Arc::clone(&self.roles),
            catalog_digest: self.catalog_digest.clone(),
            seen,
            told: Mutex::default(),
        }
    }
}

/// The heads of the tools and toolsets.
fn counted(seen: &[Seen]) -> impl Iterator<Item = &ComponentHead> {
    seen.iter()
        .filter(|seen| !matches!(seen.held, Held::Other))
        .map(|seen| &seen.head)
}

fn seen_of<'a>(seen: &'a [Seen], component_id: &str) -> Option<&'a Seen> {
    seen.binary_search_by(|seen| seen.head.component_id.as_str().cmp(component_id))
        .ok()
        .map(|at| &seen[at])
}

/// What the index keeps of each head: from `previous` when the revision is the same, else read
/// from the library.
fn read(
    store: &AgentLibraryStore,
    tenant_id: &str,
    heads: Vec<ComponentHead>,
    previous: &[Seen],
) -> Result<Vec<Seen>, String> {
    let mut seen = Vec::with_capacity(heads.len());
    let mut changed = Vec::new();
    for head in heads {
        match seen_of(previous, &head.component_id).filter(|old| old.head.revision == head.revision)
        {
            Some(old) => seen.push(Seen {
                head,
                ..old.clone()
            }),
            None => changed.push(head),
        }
    }
    store.components_at(tenant_id, &changed, |head, entry| {
        seen.push(Seen {
            head: head.clone(),
            held: held(&entry),
            definition_digest: entry.definition_digest,
        });
    })?;
    seen.sort_by(|a, b| a.head.component_id.cmp(&b.head.component_id));
    Ok(seen)
}

fn held(entry: &AgentComponentEntry) -> Held {
    let published = entry.lifecycle == AgentLibraryLifecycle::Published;
    match entry.kind {
        AgentComponentKind::Tool if published => tool(entry),
        AgentComponentKind::Toolset if published => {
            let mut allowed: Vec<String> = entry
                .requires
                .iter()
                .filter(|dependency| dependency.kind == AgentComponentKind::Tool)
                .map(|dependency| dependency.component_id.clone())
                .collect();
            allowed.sort();
            allowed.dedup();
            Held::Role(Arc::new(allowed))
        }
        AgentComponentKind::Tool | AgentComponentKind::Toolset => {
            Held::Counted(connector_of(entry))
        }
        _ => Held::Other,
    }
}

fn digest_tool(digest: &mut Sha256, tool: &Seen) {
    digest.update(tool.head.component_id.as_bytes());
    digest.update([0u8]);
    digest.update(tool.definition_digest.as_bytes());
    digest.update(*b"\n");
}

fn hex_of(digest: Sha256) -> String {
    let bytes = digest.finalize();
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn build(seen: Vec<Seen>) -> ToolIndex {
    let mut generation = 0;
    let mut roles = BTreeMap::new();
    let mut tools = Vec::new();
    let mut unpriced = Vec::new();
    let mut digest = Sha256::new();
    for component in &seen {
        let head = &component.head;
        if !matches!(component.held, Held::Other) {
            generation += head.revision;
        }
        match &component.held {
            Held::Tool(tool) if head.visible => {
                digest_tool(&mut digest, component);
                tools.push(Arc::clone(tool));
            }
            Held::Unpriced(tool) if head.visible => unpriced.push(tool.clone()),
            Held::Role(allowed) if head.visible => {
                roles.insert(head.component_id.clone(), Arc::clone(allowed));
            }
            _ => {}
        }
    }
    let catalog_digest = hex_of(digest);
    ToolIndex {
        generation,
        catalog: Arc::new(ToolCatalog::new(tools, unpriced)),
        roles: Arc::new(roles),
        catalog_digest,
        seen,
        told: Mutex::default(),
    }
}

/// The server of a tool as its publisher names it.
fn server_of(entry: &AgentComponentEntry) -> String {
    entry
        .attributes
        .get(SERVER_ATTRIBUTE)
        .cloned()
        .or_else(|| {
            entry
                .requires
                .iter()
                .find(|dependency| {
                    matches!(
                        dependency.kind,
                        AgentComponentKind::Toolset | AgentComponentKind::McpServer
                    )
                })
                .map(|dependency| dependency.component_id.clone())
        })
        .unwrap_or_default()
}

/// The connector of a tool: that of its pack, else its server.
fn connector_of(entry: &AgentComponentEntry) -> String {
    let connector = entry.attributes.get(CONNECTOR_ATTRIBUTE).cloned();
    connector.unwrap_or_else(|| server_of(entry))
}

/// What the index keeps of one published tool component. A tool that declares no schema size has
/// an unknown cost, and an unknown cost is never read as zero.
fn tool(entry: &AgentComponentEntry) -> Held {
    let server_id = server_of(entry);
    let connector = connector_of(entry);
    let AgentComponentFacts::Tool {
        schema_tokens: Some(token_cost),
        ..
    } = &entry.facts
    else {
        return Held::Unpriced(UnpricedTool {
            tool_id: entry.component_id.clone(),
            connector,
        });
    };
    let mut capabilities = entry.declared_capabilities.clone();
    capabilities.sort();
    capabilities.dedup();
    capabilities.truncate(MAX_TOOL_CAPABILITIES);
    Held::Tool(Arc::new(IndexedTool {
        connector,
        entry: ToolEntry {
            schema_version: TOOL_RELEVANCE_SCHEMA_VERSION,
            tool_id: entry.component_id.clone(),
            server_id,
            name: entry
                .attributes
                .get(NAME_ATTRIBUTE)
                .cloned()
                .unwrap_or_else(|| entry.component_id.clone()),
            description: entry.summary.clone(),
            capability_iris: BoundedVec::new(capabilities)
                .expect("capabilities were truncated to the bound"),
            token_cost: *token_cost,
        },
        embedding: entry.attributes.get(EMBEDDING_ATTRIBUTE).and_then(|text| {
            text.split(',')
                .map(|part| part.trim().parse::<i64>().ok())
                .collect::<Option<Vec<i64>>>()
        }),
        visible: true,
    }))
}
