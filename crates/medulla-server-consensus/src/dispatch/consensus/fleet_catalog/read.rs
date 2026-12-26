//! Fleet catalog reads: one consistent view of the `__commons__` records, then
//! the connector-pack components those records make visible.

use medulla_server_graph_request_boundary::dispatch::shared::timed_read;
use std::collections::BTreeMap;
use std::ops::ControlFlow;

use medulla_agent_types::agent_component::{AgentComponentEntry, AgentComponentKind};
use medulla_agent_types::agent_library::AgentLibraryLifecycle;
use medulla_catalog_types::{
    fleet_catalog::is_catalog_record_id, fleet_catalog::FleetCatalogKind,
    fleet_catalog::FleetCatalogListRequest, fleet_catalog::FleetCatalogLookup,
    fleet_catalog::FleetCatalogLookupRequest, fleet_catalog::FleetCatalogPage,
    fleet_catalog::FleetCatalogRow, fleet_catalog::SkillType,
    fleet_catalog::FLEET_CATALOG_SCHEMA_VERSION,
};
use medulla_protocol_types_result_contract::result_contract::cluster::FleetCatalogList;
use medulla_protocol_types_result_contract::result_contract::cluster::FleetCatalogLookupRows;
use medulla_protocol_types_result_contract::result_contract::cluster::ServerDesiredState;
use medulla_types_contract::contract::{BoundedVec, Digest256, ResourceId};

use super::super::registry::{live_desired_states, REGISTRY_GRAPH};
use super::project::{
    component_row, connector_bindings, discovery_row, member_prefix, parse_member_id,
    snapshot_fence, ConnectorBinding, PageCut, ProjectionInputs, VisibleDiscovery,
};
use super::records::{
    decode_record, discovery_record_id, enabled_override, override_counts, skill_type_override,
    DiscoveryBody, OverrideBody, Viewer, OVERRIDE_NODE_TYPE,
};
use super::skill_read::SkillGraphRead;
use super::*;
use medulla_catalog_types::fleet_catalog::DISCOVERY_NODE_TYPE;

/// The `__commons__` half of one read, taken under the registry graph's lock so
/// observations, overrides and registrations are one committed image.
struct CommonsView {
    commons_revision: u64,
    observed_at_ms: u64,
    discoveries: Vec<VisibleDiscovery>,
    skill_overrides: BTreeMap<String, (SkillType, u64)>,
    enabled_overrides: BTreeMap<String, (bool, u64)>,
    desired: BTreeMap<String, ServerDesiredState>,
}

impl CommonsView {
    fn inputs<'a>(
        &'a self,
        skill_graph: &'a BTreeMap<String, SkillGraphRead>,
    ) -> ProjectionInputs<'a> {
        ProjectionInputs {
            desired: &self.desired,
            skill_overrides: &self.skill_overrides,
            enabled_overrides: &self.enabled_overrides,
            skill_graph,
        }
    }
}

/// Every observation the viewer may see, in node-id order.
fn visible_discoveries(
    core: &medulla_graph_core::graph::GraphCore,
    viewer: &Viewer<'_>,
) -> Vec<VisibleDiscovery> {
    core.get_nodes_by_label(DISCOVERY_NODE_TYPE, 0)
        .into_iter()
        .filter(|(id, _)| is_catalog_record_id(id))
        .filter_map(|(_, properties)| {
            decode_record::<DiscoveryBody>(DISCOVERY_NODE_TYPE, &properties)
        })
        .filter_map(|record| {
            viewer
                .sees(&record)
                .map(|visibility| VisibleDiscovery { record, visibility })
        })
        .collect()
}

/// The tenant's live skill-type overrides, by component id.
fn live_skill_overrides(
    core: &medulla_graph_core::graph::GraphCore,
    tenant_id: &str,
) -> BTreeMap<String, (SkillType, u64)> {
    core.get_nodes_by_label(OVERRIDE_NODE_TYPE, 0)
        .into_iter()
        .filter(|(id, _)| is_catalog_record_id(id))
        .filter_map(|(_, properties)| {
            decode_record::<OverrideBody>(OVERRIDE_NODE_TYPE, &properties)
        })
        .filter(|record| record.meta.tenant_id == tenant_id && override_counts(record))
        .filter_map(|record| {
            skill_type_override(&record).map(|value| (record.body.component_id.clone(), value))
        })
        .collect()
}

/// The tenant's live `enabled` overrides, by component id.
fn live_enabled_overrides(
    core: &medulla_graph_core::graph::GraphCore,
    tenant_id: &str,
) -> BTreeMap<String, (bool, u64)> {
    core.get_nodes_by_label(OVERRIDE_NODE_TYPE, 0)
        .into_iter()
        .filter(|(id, _)| is_catalog_record_id(id))
        .filter_map(|(_, properties)| {
            decode_record::<OverrideBody>(OVERRIDE_NODE_TYPE, &properties)
        })
        .filter(|record| record.meta.tenant_id == tenant_id && override_counts(record))
        .filter_map(|record| {
            enabled_override(&record).map(|value| (record.body.component_id.clone(), value))
        })
        .collect()
}

async fn load_commons(
    state: &Arc<RwLock<ServerState>>,
    verified: &VerifiedRequestContext,
    grants: &[Digest256],
) -> Result<CommonsView, String> {
    medulla_server_graph_request_boundary::dispatch::shared::ensure_graph_resident(
        state,
        REGISTRY_GRAPH,
    )
    .await;
    let _registry_guard =
        medulla_server_api_knob_config::routed_write_coalescer::lock_graph(REGISTRY_GRAPH).await;
    let (core, authority) = {
        let current = timed_read(state).await;
        medulla_server_graph_request_boundary::dispatch::shared::authorized_graph_read(
            &current,
            REGISTRY_GRAPH,
            verified,
            "fleet catalog authority is unavailable",
        )?
    };
    let observed_at_ms = medulla_kernel::kernel::dispatch_support::authoritative_now_ms();
    let principal = verified.principal_persistence_id();
    let viewer = Viewer {
        tenant_id: verified.tenant(),
        principal: &principal,
        grants,
    };
    Ok(CommonsView {
        commons_revision: core.version(),
        observed_at_ms,
        discoveries: visible_discoveries(&core, &viewer),
        skill_overrides: live_skill_overrides(&core, verified.tenant()),
        enabled_overrides: live_enabled_overrides(&core, verified.tenant()),
        desired: live_desired_states(&core, observed_at_ms, |node_id, properties| {
            authority.can_see_node(properties, core.is_schema_node(node_id))
        }),
    })
}

/// Where connector-pack components are read from. The owner is `redb`-backed;
/// a build without it serves observations only and says so by name.
#[cfg(feature = "redb")]
type ComponentStore = Arc<medulla_persistence_records::agent_library::AgentLibraryStore>;
/// Uninhabited without `redb`: `component_store` refuses first, so the member
/// reads below can never be reached with one.
#[cfg(not(feature = "redb"))]
type ComponentStore = std::convert::Infallible;

#[cfg(not(feature = "redb"))]
const COMPONENTS_UNAVAILABLE: &str =
    "fleet catalog content is not available in this build (requires the `redb` feature)";

#[cfg(feature = "redb")]
async fn component_store(state: &Arc<RwLock<ServerState>>) -> Result<ComponentStore, String> {
    medulla_persistence_records::agent_library::shared_agent_library(state).await
}

#[cfg(not(feature = "redb"))]
async fn component_store(_state: &Arc<RwLock<ServerState>>) -> Result<ComponentStore, String> {
    Err(COMPONENTS_UNAVAILABLE.to_string())
}

/// The components as they were at one moment: every connector of a page is read there.
#[cfg(feature = "redb")]
type Members = medulla_persistence_records::catalog_snapshot::CatalogSnapshot;
#[cfg(not(feature = "redb"))]
type Members = std::convert::Infallible;

#[cfg(feature = "redb")]
fn members(store: &ComponentStore, tenant_id: &str) -> Result<Members, String> {
    store.catalog_snapshot(tenant_id)
}

#[cfg(not(feature = "redb"))]
fn members(store: &ComponentStore, _tenant_id: &str) -> Result<Members, String> {
    match *store {}
}

/// The import a connector stands at, or none when it has no pack.
#[cfg(feature = "redb")]
fn pack_of(members: &Members, connector: &str) -> Result<Option<(String, u64)>, String> {
    let head = members.head(connector)?.map(|(row, _)| row.head);
    Ok(head.map(|head| (head.record_id, head.binding_revision)))
}

#[cfg(not(feature = "redb"))]
fn pack_of(members: &Members, _connector: &str) -> Result<Option<(String, u64)>, String> {
    match *members {}
}

#[cfg(feature = "redb")]
fn visit_heads(
    members: &Members,
    prefix: &str,
    after: Option<&str>,
    visit: impl FnMut(AgentComponentEntry) -> Result<ControlFlow<()>, String>,
) -> Result<(), String> {
    members.heads(prefix, after, visit)
}

#[cfg(not(feature = "redb"))]
fn visit_heads(
    members: &Members,
    _prefix: &str,
    _after: Option<&str>,
    _visit: impl FnMut(AgentComponentEntry) -> Result<ControlFlow<()>, String>,
) -> Result<(), String> {
    match *members {}
}

#[cfg(feature = "redb")]
fn member_head(
    store: &ComponentStore,
    tenant_id: &str,
    component_id: &str,
) -> Result<Option<AgentComponentEntry>, String> {
    store.current_component(tenant_id, component_id)
}

#[cfg(not(feature = "redb"))]
fn member_head(
    store: &ComponentStore,
    _tenant_id: &str,
    _component_id: &str,
) -> Result<Option<AgentComponentEntry>, String> {
    match *store {}
}

/// The engine-held body of one skill revision, verified by the blob owner;
/// `None` when it cannot be read (the row then says `RENDER_BODY_MISSING`).
#[cfg(feature = "blob")]
async fn read_skill_body(
    state: &Arc<RwLock<ServerState>>,
    store: &ComponentStore,
    tenant_id: &str,
    entry: &AgentComponentEntry,
) -> Option<Vec<u8>> {
    use medulla_server_blob::blob::BlobStateExt;

    let pointer = store
        .connector_pack_content_pointer(tenant_id, &entry.component_id, Some(entry.entry_revision))
        .ok()?;
    let blob = state.read().await.blob_cursors().cloned()?;
    let tenant_id = tenant_id.to_string();
    medulla_kernel::kernel::dispatch_support::spawn_blocking(move || {
        medulla_server_blob::blob::engine_bodies::read_engine_body(
            blob.store.as_ref(),
            &tenant_id,
            &pointer.engine_manifest_digest,
            pointer.body_sha256,
            pointer.length,
        )
        .ok()
    })
    .await
    .ok()
    .flatten()
}

/// A build without the `blob` feature holds no readable body.
#[cfg(not(feature = "blob"))]
async fn read_skill_body(
    _state: &Arc<RwLock<ServerState>>,
    _store: &ComponentStore,
    _tenant_id: &str,
    _entry: &AgentComponentEntry,
) -> Option<Vec<u8>> {
    None
}

/// Load what each listed skill's rendering reads: its body, and whether every
/// ontology component it references is a published component of the tenant.
async fn load_skill_graph(
    state: &Arc<RwLock<ServerState>>,
    store: &ComponentStore,
    tenant_id: &str,
    entries: Vec<&AgentComponentEntry>,
    out: &mut BTreeMap<String, SkillGraphRead>,
) {
    for entry in entries {
        if entry.kind != AgentComponentKind::Skill {
            continue;
        }
        let body = read_skill_body(state, store, tenant_id, entry).await;
        let defined = |term: &str| {
            matches!(
                member_head(store, tenant_id, term),
                Ok(Some(head)) if head.kind == AgentComponentKind::Ontology
                    && head.lifecycle == AgentLibraryLifecycle::Published
            )
        };
        out.insert(
            entry.component_id.clone(),
            SkillGraphRead::from_entry(entry, body, defined),
        );
    }
}

/// A member of a page and the binding it is shown through.
type Shown = (AgentComponentEntry, ConnectorBinding);

/// Cut one page of the members the viewer sees, by connector and then by id. Each connector is
/// shown through its widest binding.
fn cut_members(
    view: &CommonsView,
    members: &Members,
    request: &FleetCatalogListRequest,
) -> Result<(FleetCatalogPage, Vec<Shown>), String> {
    let bindings = connector_bindings(&view.discoveries);
    let mut stand = Vec::with_capacity(bindings.len());
    for binding in &bindings {
        let connector = binding.connector.as_str();
        let desired = view.desired.get(&binding.server_name);
        let pack = pack_of(members, connector)?;
        stand.push((
            connector,
            &binding.server_name,
            &binding.visibility,
            desired,
            pack,
        ));
    }
    let shown = (stand, &view.skill_overrides, &view.enabled_overrides);
    let mut cut = PageCut::new(request, snapshot_fence(request, &shown)?)?;
    let reached = cut.after().and_then(parse_member_id);
    // The rendering of a skill changes neither whether it is listed nor whether it matches.
    let unread = BTreeMap::new();
    let inputs = view.inputs(&unread);
    let mut full = false;
    for binding in &bindings {
        let before = |(connector, _): &(ResourceId, _)| binding.connector < *connector;
        if full || reached.as_ref().is_some_and(before) {
            continue;
        }
        let Some(prefix) = member_prefix(&binding.connector, request.kind) else {
            continue;
        };
        let after = cut.after().filter(|after| after.starts_with(&prefix));
        visit_heads(members, &prefix, after, |entry| {
            let Some(row) = component_row(request.kind, &entry, binding, &inputs) else {
                return Ok(ControlFlow::Continue(()));
            };
            let offered = cut.offer(&row, || (entry, binding.clone()));
            full = offered.is_break();
            Ok(offered)
        })?;
    }
    cut.finish(view.commons_revision, view.observed_at_ms)
}

async fn list_members(
    state: &Arc<RwLock<ServerState>>,
    tenant_id: &str,
    view: CommonsView,
    request: &FleetCatalogListRequest,
) -> Result<FleetCatalogPage, String> {
    let store = component_store(state).await?;
    let (reader, tenant, asked) = (store.clone(), tenant_id.to_string(), request.clone());
    // The first page goes through every member, so it does not hold a thread of the server.
    let cut = medulla_kernel::kernel::dispatch_support::spawn_blocking(move || {
        let cut = cut_members(&view, &members(&reader, &tenant)?, &asked)?;
        Ok::<_, String>((view, cut))
    });
    let (view, (mut page, shown)) = cut.await.map_err(|error| error.to_string())??;
    let mut skill_graph = BTreeMap::new();
    if request.kind == FleetCatalogKind::Skills {
        let entries = shown.iter().map(|(entry, _)| entry).collect();
        load_skill_graph(state, &store, tenant_id, entries, &mut skill_graph).await;
    }
    let inputs = view.inputs(&skill_graph);
    let rows = shown
        .iter()
        .filter_map(|(entry, binding)| component_row(request.kind, entry, binding, &inputs));
    page.rows = BoundedVec::new(rows.collect())?;
    Ok(page)
}

/// Cut one page of the observations the viewer sees, in the order of their ids.
fn list_discoveries(
    view: &CommonsView,
    request: &FleetCatalogListRequest,
) -> Result<FleetCatalogPage, String> {
    let mut rows: Vec<FleetCatalogRow> = view.discoveries.iter().map(discovery_row).collect();
    rows.sort_by(|left, right| left.key().1.cmp(right.key().1));
    let mut cut = PageCut::new(request, snapshot_fence(request, &rows)?)?;
    let after = cut.after();
    let behind = rows.iter().filter(|row| Some(row.key().1) > after);
    for row in behind {
        if cut.offer(row, || row.clone()).is_break() {
            break;
        }
    }
    let (mut page, kept) = cut.finish(view.commons_revision, view.observed_at_ms)?;
    page.rows = BoundedVec::new(kept)?;
    Ok(page)
}

async fn list_page(
    state: &Arc<RwLock<ServerState>>,
    verified: &VerifiedRequestContext,
    request: &FleetCatalogListRequest,
) -> Result<FleetCatalogPage, String> {
    let view = load_commons(state, verified, request.grant_digests.as_slice()).await?;
    if request.kind == FleetCatalogKind::Discoveries || view.discoveries.is_empty() {
        return list_discoveries(&view, request);
    }
    list_members(state, verified.tenant(), view, request).await
}

/// Resolve one lookup id against the view, or `None` when it names nothing the
/// caller may see.
async fn lookup_one(
    state: &Arc<RwLock<ServerState>>,
    store: &ComponentStore,
    tenant_id: &str,
    view: &CommonsView,
    bindings: &[ConnectorBinding],
    id: &str,
) -> Result<Option<FleetCatalogRow>, String> {
    if let Some(row) = lookup_discovery(view, id) {
        return Ok(Some(row));
    }
    let Some((connector, kind)) = parse_member_id(id) else {
        return Ok(None);
    };
    let Some(binding) = bindings
        .iter()
        .find(|binding| binding.connector == connector)
    else {
        return Ok(None);
    };
    let Some(entry) = member_head(store, tenant_id, id)? else {
        return Ok(None);
    };
    let mut skill_graph = BTreeMap::new();
    if kind == FleetCatalogKind::Skills {
        load_skill_graph(state, store, tenant_id, vec![&entry], &mut skill_graph).await;
    }
    Ok(component_row(
        kind,
        &entry,
        binding,
        &view.inputs(&skill_graph),
    ))
}

/// Whether `id` names a pack member of a connector some visible observation
/// binds -- the only case a lookup has to open the component owner for.
fn names_bound_member(bindings: &[ConnectorBinding], id: &str) -> bool {
    let Some((connector, _)) = parse_member_id(id) else {
        return false;
    };
    bindings
        .iter()
        .any(|binding| binding.connector == connector)
}

async fn lookup_rows(
    state: &Arc<RwLock<ServerState>>,
    verified: &VerifiedRequestContext,
    request: &FleetCatalogLookupRequest,
) -> Result<FleetCatalogLookup, String> {
    let view = load_commons(state, verified, request.grant_digests.as_slice()).await?;
    let bindings = connector_bindings(&view.discoveries);
    let needs_components = request
        .ids
        .iter()
        .any(|id| names_bound_member(&bindings, id));
    let store = if needs_components {
        Some(component_store(state).await?)
    } else {
        None
    };
    let mut rows: Vec<FleetCatalogRow> = Vec::new();
    for id in request.ids.iter() {
        if rows.iter().any(|row| row.key().1 == id) {
            continue;
        }
        let found = match &store {
            Some(store) => {
                lookup_one(state, store, verified.tenant(), &view, &bindings, id).await?
            }
            None => lookup_discovery(&view, id),
        };
        rows.extend(found);
    }
    Ok(FleetCatalogLookup {
        schema_version: FLEET_CATALOG_SCHEMA_VERSION,
        rows: BoundedVec::new(rows)?,
        commons_revision: view.commons_revision,
        observed_at_ms: view.observed_at_ms,
    })
}

/// The observation half of a lookup, for a request that names no visible
/// component and so never opens the component owner.
fn lookup_discovery(view: &CommonsView, id: &str) -> Option<FleetCatalogRow> {
    view.discoveries
        .iter()
        .find(|discovery| {
            discovery_record_id(
                &discovery.record.body.server_name,
                &discovery.record.body.scope,
            ) == id
        })
        .map(discovery_row)
}

pub async fn list(
    state: &Arc<RwLock<ServerState>>,
    req_id: u64,
    verified: &VerifiedRequestContext,
    request: FleetCatalogListRequest,
) -> Response {
    medulla_server_graph_request_boundary::dispatch::shared::typed_response::<FleetCatalogList>(
        req_id,
        list_page(state, verified, &request).await,
    )
}

pub async fn lookup(
    state: &Arc<RwLock<ServerState>>,
    req_id: u64,
    verified: &VerifiedRequestContext,
    request: FleetCatalogLookupRequest,
) -> Response {
    medulla_server_graph_request_boundary::dispatch::shared::typed_response::<FleetCatalogLookupRows>(
        req_id,
        lookup_rows(state, verified, &request).await,
    )
}
