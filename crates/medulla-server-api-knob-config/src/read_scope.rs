//! Read scope of a served read: the visible knowledge units of the verified
//! caller (MEDULLA-IDENTITY-R023.3/.4) and the tenant predicate (MEDULLA-IDENTITY-R610.3/.4).
//!
//! Both are derived from the verified request carrier, never from request
//! fields or query text. The view is narrowed once, at the read chokepoint, so
//! every row, count and aggregate of the answer is computed over what the caller
//! may see.

use std::cell::OnceCell;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use medulla_graph_core::graph::{GraphCore, GraphView};
use serde_json::{Map, Value};
use {
    medulla_identity_core_types_relations::segment::visible_units,
    medulla_identity_core_types_relations::segment::UnitOutOfScope,
    medulla_identity_core_types_relations::segment::UnitPrincipal,
    medulla_identity_core_types_relations::segment::MAX_AUDITED_UNIT_IDS,
};
use {
    medulla_identity_core_types_relations::tenancy::scope_predicate,
    medulla_identity_core_types_relations::tenancy::TenancyError,
    medulla_identity_core_types_relations::tenancy::TenantId,
    medulla_identity_core_types_relations::tenancy::TenantParent,
    medulla_identity_core_types_relations::tenancy::TenantTree,
};

use crate::carrier::GraphReadAuthority;
use crate::row_sight::RowReads;

use medulla_graph_core::rls::Reader;
use medulla_graph_core::rls::MARKING_SCOPE_PREFIX;
use medulla_isolation::isolation::principal_rows::{
    is_label, kept_from, node_unit, METADATA_LABELS,
};
use medulla_isolation::isolation::principal_rows::{ReadPrincipal, KNOWLEDGE_UNIT_LABEL};

/// The label of a stored tenant parent link node (keys `tenant`, `parent`, `shared`).
use medulla_row_guards::authority_guard::TENANT_PARENT_LABEL;
/// The node key that places a node in a tenant's graph.
pub const TENANT_KEY: &str = medulla_types::tenant_identity::NODE_TENANT_PROPERTY;

/// The verified reader of one served read.
#[derive(Debug, Clone)]
pub struct ReadCaller {
    /// The reader as the unit visibility rules see it.
    pub principal: UnitPrincipal,
    /// The verified tenant, when it is a valid tenant id.
    pub tenant: Option<TenantId>,
    /// The markings the caller holds: one per `marking:<name>` scope of the verified
    /// carrier.
    pub held_markings: BTreeSet<String>,
    /// Whether the person reads or one of the agents.
    pub reader: Reader,
}

impl ReadCaller {
    /// The caller of a read authority. The placement of a unit is the graph it is
    /// stored in, so the reader's placement is the graph the read targets.
    pub fn from_authority(authority: Option<&GraphReadAuthority>, graph_name: &str) -> Self {
        let carrier = authority.and_then(GraphReadAuthority::carrier);
        let tenant_raw = carrier
            .map(|c| c.log_owner().0.to_owned())
            .unwrap_or_default();
        // MEDULLA-IDENTITY-R023.3: the unit principal is the verified request
        // principal, never the agent carrying the request.
        let id = authority
            .map(GraphReadAuthority::verified_principal)
            .unwrap_or_default()
            .to_owned();
        Self {
            reader: authority.map_or(Reader::Unknown, |authority| authority.reader().clone()),
            held_markings: carrier
                .map(|c| {
                    c.scopes()
                        .iter()
                        .filter_map(|scope| scope.strip_prefix(MARKING_SCOPE_PREFIX))
                        .map(str::to_owned)
                        .collect()
                })
                .unwrap_or_default(),
            tenant: TenantId::new(&tenant_raw).ok(),
            principal: UnitPrincipal {
                id,
                placement: graph_name.to_owned(),
                tenant: tenant_raw,
            },
        }
    }
}

fn contains(haystack: &[u8], needle: &[u8]) -> bool {
    haystack.windows(needle.len()).any(|w| w == needle)
}

fn text<'a>(map: &'a Map<String, Value>, key: &str) -> Option<&'a str> {
    map.get(key).and_then(Value::as_str)
}

/// Decoded node objects of `view` whose blob contains `needle`.
fn nodes_with<'a>(
    view: &'a GraphView,
    needle: &'a [u8],
) -> impl Iterator<Item = (&'a String, Map<String, Value>)> + 'a {
    view.node_properties
        .iter()
        .filter(move |(_, blob)| contains(blob, needle))
        .filter_map(|(id, _)| view.node_row_object(id).map(|map| (id, map)))
}

/// What a unit scan found: ids the caller may see and ids it may not.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct UnitScan {
    /// Visible unit ids, ordered by id.
    pub visible: Vec<String>,
    /// Unit ids the caller may not see (foreign private, superseded, other tenant).
    pub hidden: BTreeSet<String>,
}

/// Split the `KnowledgeUnit` nodes of `view` into visible and hidden for `caller`.
pub fn scan_units(view: &GraphView, caller: &ReadCaller) -> UnitScan {
    scan_unit_rows(nodes_with(view, KNOWLEDGE_UNIT_LABEL.as_bytes()), caller)
}

fn scan_unit_rows<'a>(
    rows: impl Iterator<Item = (&'a String, Map<String, Value>)>,
    caller: &ReadCaller,
) -> UnitScan {
    let mut units = Vec::new();
    // Keyed by unit id: an owner is the pair (tenant, principal), never the principal id alone.
    let mut owners: BTreeMap<String, UnitPrincipal> = BTreeMap::new();
    for (id, map) in rows {
        if let Some((unit, owner)) = node_unit(id, &map) {
            let mut owner = owner;
            owner.placement.clone_from(&caller.principal.placement);
            owners.insert(unit.id.clone(), owner);
            units.push(unit);
        }
    }
    let visible: Vec<String> = visible_units(&caller.principal, &owners, &units)
        .into_iter()
        .map(|u| u.id.clone())
        .collect();
    let seen: BTreeSet<&str> = visible.iter().map(String::as_str).collect();
    let hidden = units
        .iter()
        .map(|u| u.id.clone())
        .filter(|id| !seen.contains(id.as_str()))
        .collect();
    UnitScan { visible, hidden }
}

impl ReadCaller {
    /// Whether the caller holds every marking in `markings`.
    pub fn holds_all(&self, markings: &[String]) -> bool {
        markings.iter().all(|m| self.held_markings.contains(m))
    }
}

/// The rows whose markings the caller does not hold (MEDULLA-IDENTITY-R944). Such a row is
/// redacted, not refused: it stays in the view as an id with the names of what is missing.
fn redacted_nodes(view: &GraphView, caller: &ReadCaller) -> Vec<String> {
    view.node_properties
        .iter()
        .filter(|(_, blob)| {
            medulla_graph_core::row_markings::missing_markings(blob, &caller.held_markings)
                .is_some()
        })
        .map(|(id, _)| id.clone())
        .collect()
}

/// The principal `id` of `tenant` as the rows of principals name their owner.
#[must_use]
pub fn read_principal(id: &str, tenant: &str, reader: Reader) -> ReadPrincipal {
    let persistence_id = crate::mutation_batch::identity_metadata::principal_persistence_id(id);
    ReadPrincipal::new(id, persistence_id, tenant, reader)
}

/// The ids of the principal metadata the caller may not read: a record is its owner's, except a
/// shared `Preference` (MEDULLA-IDENTITY-R023.8).
fn hidden_metadata(view: &GraphView, caller: &ReadCaller) -> BTreeSet<String> {
    let reader = read_principal(
        &caller.principal.id,
        &caller.principal.tenant,
        caller.reader.clone(),
    );
    let mut hidden = BTreeSet::new();
    for label in METADATA_LABELS {
        for (id, map) in nodes_with(view, label.as_bytes()) {
            if is_label(&map, label) && kept_from(id, &map, Some(&reader), "") {
                hidden.insert(id.clone());
            }
        }
    }
    hidden
}

/// The node variables a plan binds: each row source, in plan order. A filter and `AS OF` read the
/// graph as the first step of a plan and bind it there.
#[cfg(feature = "query")]
pub fn bound_variables(plan: &medulla_query_types::wire::Plan) -> Vec<String> {
    use medulla_query_types::wire::Op;
    plan.ops
        .iter()
        .enumerate()
        .filter_map(|(place, op)| match op {
            Op::Filter { .. } | Op::AsOf { .. } if place == 0 => Some("n".to_owned()),
            Op::Scan { label } if !label.is_empty() => Some(label.clone()),
            Op::Scan { .. } | Op::ScanAll {} => Some("n".to_owned()),
            Op::Filter { .. }
            | Op::Traverse { .. }
            | Op::Expand { .. }
            | Op::Propagate { .. }
            | Op::Rank { .. }
            | Op::RankEmbed { .. }
            | Op::RankNodeDistance { .. }
            | Op::RankMentions {}
            | Op::RankMmr { .. }
            | Op::AsOf { .. }
            | Op::Window { .. }
            | Op::WindowAgg { .. } => None,
            _ => Some("n".to_owned()),
        })
        .collect()
}

/// The tenant tree of the `TenantParent` link nodes among `rows`.
fn stored_tenant_tree(rows: impl Iterator<Item = Map<String, Value>>) -> TenantTree {
    let mut tree = TenantTree::default();
    let mut shared = Vec::new();
    for map in rows {
        if !is_label(&map, TENANT_PARENT_LABEL) {
            continue;
        }
        let (Some(tenant), Some(parent)) = (text(&map, TENANT_KEY), text(&map, "parent")) else {
            continue;
        };
        if let Ok(link) = TenantParent::new(tenant, parent) {
            let _ = tree.link(link);
        }
        if map.get("shared").and_then(Value::as_bool) == Some(true) {
            if let Ok(parent) = TenantId::new(parent) {
                shared.push(parent);
            }
        }
    }
    for tenant in shared {
        tree.share(tenant);
    }
    tree
}

/// The tenants `reader_tenant` may read: its own and its sharing ancestors,
/// as the RECORDED tenant ids of the tenant-tree rows stored in `view`
/// (MEDULLA-IDENTITY-R765.1/.2: the reach is a recorded fact, never parsed
/// from a graph name). This is the one reach every tenant check consults
/// (bulk filter, point read and `scope_view`); the commons carry no tenant.
pub fn tenant_reach(view: &GraphView, reader_tenant: &str) -> BTreeSet<String> {
    let mut links: Vec<_> = nodes_with(view, TENANT_PARENT_LABEL.as_bytes()).collect();
    links.sort_unstable_by_key(|(id, _)| *id);
    let reach = reach_of(links.into_iter().map(|(_, map)| map), reader_tenant);
    match view.present.as_ref() {
        Some(now) => &reach & &tenant_reach(now, reader_tenant),
        None => reach,
    }
}

/// [`tenant_reach`] of a graph in memory, read from its link rows alone and without a copy of
/// the graph. Both read the links in the order of their ids, so two links of one tenant that
/// contradict each other give the same reach.
pub fn tenant_reach_of(core: &GraphCore, reader_tenant: &str) -> BTreeSet<String> {
    let links = crate::rights_rows::rows_of_label(core, TENANT_PARENT_LABEL);
    let reach = reach_of(
        links.iter().filter_map(|(_, blob)| object(blob)),
        reader_tenant,
    );
    if !core.is_superseded() {
        return reach;
    }
    // A tenant the reader reaches no more counts at once, also for an older image.
    let now = || tenant_reach_of(core, reader_tenant);
    &reach & &medulla_semantic_index::unreadable::at_present(now)
}

fn reach_of(
    links: impl Iterator<Item = Map<String, Value>>,
    reader_tenant: &str,
) -> BTreeSet<String> {
    TenantId::new(reader_tenant)
        .ok()
        .map(|tenant| {
            stored_tenant_tree(links)
                .reachable_tenants(&tenant)
                .into_iter()
                .map(|id| id.as_str().to_owned())
                .collect()
        })
        .unwrap_or_default()
}

/// Whether a row stamped with tenant `owner` may be read by `reader_tenant`, whose reach is
/// `reach` (the recorded tenant ids of [`tenant_reach`]): the same tenant (either spelling)
/// or a tenant in the reach. MEDULLA-IDENTITY-R765.2: the decision reads recorded ids only —
/// no graph name is parsed to make it.
pub fn tenant_admits(owner: &str, reader_tenant: &str, reach: &BTreeSet<String>) -> bool {
    medulla_types::tenant_identity::same_tenant(owner, reader_tenant)
        || reach
            .iter()
            .any(|tenant| medulla_types::tenant_identity::same_tenant(tenant, owner))
}

/// The node ids of `view` stamped with a `tenant` the reader may not read: the reader's own
/// tenant and the tenants its tenant tree reaches are visible, every other tenant's node is not.
/// A node with no `tenant` stamp is not decided here. This is the tenant leg of the one read
/// projection, so every read of a projected graph (neighborhood, graph algorithms, record reads,
/// SPARQL, SQL) narrows by tenant, not one path at a time.
pub fn foreign_tenant_nodes(
    view: &GraphView,
    reader_tenant: &str,
    reach: &BTreeSet<String>,
) -> BTreeSet<String> {
    nodes_with(view, TENANT_KEY.as_bytes())
        .filter_map(|(id, map)| {
            let owner = text(&map, TENANT_KEY)?;
            (!tenant_admits(owner, reader_tenant, reach)).then(|| id.clone())
        })
        .collect()
}

/// Remove every node of a tenant `reader_tenant` does not read, and keep in `view` which tenants
/// it reads: the links that say so may be hidden from the reader.
pub fn narrow_to_tenants(view: &mut GraphView, reader_tenant: &str, reach: &BTreeSet<String>) {
    let foreign = foreign_tenant_nodes(view, reader_tenant, reach);
    remove_nodes(view, &foreign);
    view.tenant_reach = Some(Arc::new(reach.clone()));
}

/// Remove `hidden` nodes, and every edge touching one, from `view`.
pub fn remove_nodes(view: &mut GraphView, hidden: &BTreeSet<String>) {
    for id in hidden {
        if let Some(index) = view.node_map.remove(id) {
            view.graph.remove_node(index);
        }
        view.node_properties.remove(id);
    }
    view.edge_properties
        .retain(|(s, t), _| !hidden.contains(s) && !hidden.contains(t));
}

/// Lay the uncommitted writes of an open transaction over the rows its caller may read.
///
/// `narrow` removes the rows the caller may not read. An id that such a row holds stays absent
/// even when the transaction writes to it: the commit refuses that write, and a row laid over it
/// would take the links and the embedding of the stored one.
pub fn overlay_own_writes(
    view: &mut GraphView,
    narrow: impl Fn(&mut GraphView),
    overlay: impl FnOnce(&mut GraphView),
) {
    let mut hidden: BTreeSet<String> = view.node_map.keys().cloned().collect();
    narrow(view);
    hidden.retain(|id| !view.node_map.contains_key(id));
    overlay(view);
    narrow(view);
    hidden.retain(|id| view.node_map.contains_key(id));
    remove_nodes(view, &hidden);
    // Nothing made from rows that may be rolled back is kept on the graph.
    #[cfg(feature = "result-cache")]
    {
        view.projection_scope = None;
    }
}

/// The outcome of narrowing a view to what the caller may read.
pub struct ScopedView {
    /// The narrowed view (the input view when nothing was hidden).
    pub view: Arc<GraphView>,
    /// Unit ids hidden from the caller.
    pub hidden_count: usize,
    /// Up to [`MAX_AUDITED_UNIT_IDS`] ids of the units the caller can see.
    pub unit_ids: Vec<String>,
}

/// The rows of `view` whose content the caller may not read: the knowledge units and the
/// principal metadata of others, and the nodes it holds no clearance for.
pub fn withheld_rows(view: &GraphView, caller: &ReadCaller) -> BTreeSet<String> {
    let mut withheld = scan_units(view, caller).hidden;
    withheld.extend(hidden_metadata(view, caller));
    withheld.extend(redacted_nodes(view, caller));
    withheld
}

/// Narrow `view` to the caller's tenant and visible units. Refuses an unscopable
/// plan (`QUERY_UNSCOPABLE`) before anything runs.
pub fn scope_view(
    view: Arc<GraphView>,
    caller: &ReadCaller,
    plan_variables: &[String],
) -> Result<ScopedView, TenancyError> {
    let mut hidden: BTreeSet<String> = BTreeSet::new();
    if let Some(tenant) = caller.tenant.as_ref() {
        // The predicate binds to the first node variable of the plan; the view is
        // narrowed so it holds for every variable and every entry point alike.
        scope_predicate(plan_variables, tenant)?;
        let reach = view
            .tenant_reach
            .clone()
            .unwrap_or_else(|| Arc::new(tenant_reach(&view, tenant.as_str())));
        hidden.extend(foreign_tenant_nodes(&view, tenant.as_str(), &reach));
    }
    let scan = scan_units(&view, caller);
    // The units of other principals are gone already from a copy made for the request.
    let hidden_count = view.hidden_units + scan.hidden.len();
    hidden.extend(scan.hidden);
    hidden.extend(hidden_metadata(&view, caller));
    let mut unit_ids = scan.visible;
    unit_ids.truncate(MAX_AUDITED_UNIT_IDS);
    let redacted: Vec<String> = redacted_nodes(&view, caller)
        .into_iter()
        .filter(|id| !hidden.contains(id))
        .collect();
    if hidden.is_empty() && redacted.is_empty() {
        return Ok(ScopedView {
            view,
            hidden_count,
            unit_ids,
        });
    }
    let mut narrowed = (*view).clone();
    for id in &hidden {
        if let Some(index) = narrowed.node_map.remove(id) {
            narrowed.graph.remove_node(index);
        }
        narrowed.node_properties.remove(id);
    }
    narrowed
        .edge_properties
        .retain(|(s, t), _| !hidden.contains(s) && !hidden.contains(t));
    medulla_graph_core::row_markings::withhold_marked_rows(&mut narrowed, &caller.held_markings);
    // This copy lacks superseded units, which the one it was made from still holds.
    narrowed.reader = format!(
        "{}\0scoped\0{}\0{}",
        narrowed.reader, caller.principal.tenant, caller.principal.id
    );
    Ok(ScopedView {
        view: Arc::new(narrowed),
        hidden_count,
        unit_ids,
    })
}

/// The check of rows read by their ids: a `KnowledgeUnit` the caller may not see refuses
/// `UNIT_OUT_OF_SCOPE` naming the id only. Any other row passes. Which units the caller sees
/// depends on the others (a newer version supersedes one), so the first unit reads the unit rows
/// of the graph, and nothing else of it; every later one of the same read uses that answer.
pub struct UnitReads<'a> {
    reads: &'a RowReads<'a>,
    caller: ReadCaller,
    units: UnitCell,
}

/// The unit rows of a graph as the caller reads them, and which of them refuse a read.
pub(crate) struct UnitRows {
    rows: BTreeMap<String, Vec<u8>>,
    hidden: BTreeSet<String>,
}

impl UnitRows {
    fn read(reads: &RowReads<'_>, caller: &ReadCaller) -> Self {
        let rows: BTreeMap<String, Vec<u8>> =
            crate::rights_rows::rows_of_label(reads.core, KNOWLEDGE_UNIT_LABEL)
                .into_iter()
                .filter_map(|(id, blob)| {
                    let read = reads.readable(&id, blob)?;
                    Some((id, read))
                })
                .collect();
        let decoded = rows
            .iter()
            .filter_map(|(id, blob)| Some((id, object(blob)?)));
        let hidden = scan_unit_rows(decoded, caller).hidden;
        Self { rows, hidden }
    }

    /// Whether the unit `id` that was read as `blob` is hidden from the caller. The answer for the
    /// rows in memory holds when the row is one of them; otherwise the row counts as it was read.
    fn hides(&self, id: &str, blob: &[u8], map: Map<String, Value>, caller: &ReadCaller) -> bool {
        if self.rows.get(id).is_some_and(|row| row == blob) {
            return self.hidden.contains(id);
        }
        let own = id.to_owned();
        let others = self
            .rows
            .iter()
            .filter(|(other, _)| **other != own)
            .filter_map(|(other, blob)| Some((other, object(blob)?)));
        let scan = scan_unit_rows(others.chain([(&own, map)]), caller);
        scan.hidden.contains(&own)
    }
}

/// The unit rows of one read, taken from the graph when the first unit asks for them.
pub(crate) type UnitCell = OnceCell<UnitRows>;

fn unit_is_hidden(
    reads: &RowReads<'_>,
    caller: &ReadCaller,
    units: &UnitCell,
    id: &str,
    blob: &[u8],
    map: Map<String, Value>,
) -> bool {
    let units = units.get_or_init(|| UnitRows::read(reads, caller));
    units.hides(id, blob, map, caller)
}

/// Whether [`withheld_rows`] holds the row `id`, stored as `blob`, whose content the row rules
/// give the caller: a knowledge unit or the metadata of a principal it may not read, or a row
/// it holds no clearance for.
pub(crate) fn withheld_row(
    reads: &RowReads<'_>,
    caller: &ReadCaller,
    units: &UnitCell,
    id: &str,
    blob: &[u8],
) -> bool {
    if medulla_graph_core::row_markings::missing_markings(blob, &caller.held_markings).is_some() {
        return true;
    }
    let named = |label: &&str| contains(blob, label.as_bytes());
    let unit = named(&KNOWLEDGE_UNIT_LABEL);
    let labels: Vec<&str> = METADATA_LABELS.into_iter().filter(|l| named(l)).collect();
    if !unit && labels.is_empty() {
        return false;
    }
    let Some(map) = object(blob) else {
        return false;
    };
    let reader = read_principal(
        &caller.principal.id,
        &caller.principal.tenant,
        caller.reader.clone(),
    );
    let metadata = |label: &str| is_label(&map, label) && kept_from(id, &map, Some(&reader), "");
    labels.into_iter().any(metadata)
        || (unit
            && is_label(&map, KNOWLEDGE_UNIT_LABEL)
            && unit_is_hidden(reads, caller, units, id, blob, map))
}

impl<'a> UnitReads<'a> {
    /// The check for the rows of `reads`.
    pub fn new(reads: &'a RowReads<'a>) -> Self {
        Self {
            reads,
            caller: ReadCaller::from_authority(Some(reads.authority), ""),
            units: UnitCell::default(),
        }
    }

    /// Check the row `id`, whose content for this caller is `blob`.
    pub fn check(&self, id: &str, blob: &[u8]) -> Result<(), UnitOutOfScope> {
        if !contains(blob, KNOWLEDGE_UNIT_LABEL.as_bytes()) {
            return Ok(());
        }
        let Some(map) = object(blob).filter(|map| is_label(map, KNOWLEDGE_UNIT_LABEL)) else {
            return Ok(());
        };
        if unit_is_hidden(self.reads, &self.caller, &self.units, id, blob, map) {
            Err(UnitOutOfScope(id.to_owned()))
        } else {
            Ok(())
        }
    }
}

fn object(blob: &[u8]) -> Option<Map<String, Value>> {
    match medulla_types::msgpack::decode_property_value(blob) {
        Ok(Value::Object(map)) => Some(map),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use medulla_graph_core::graph::GraphCore;

    fn put(core: &GraphCore, id: &str, props: Value) {
        core.add_node(id.into(), rmp_serde::to_vec_named(&props).unwrap());
    }

    fn unit(core: &GraphCore, id: &str, owner: &str, scope: &str) {
        put(
            core,
            id,
            serde_json::json!({
                "node_type": "KnowledgeUnit", "owner": owner, "owner_tenant": "acme",
                "version": 1, "share_scope": scope,
            }),
        );
    }

    fn caller(id: &str, tenant: &str) -> ReadCaller {
        ReadCaller {
            principal: UnitPrincipal {
                id: id.into(),
                placement: "g".into(),
                tenant: tenant.into(),
            },
            tenant: TenantId::new(tenant).ok(),
            held_markings: BTreeSet::new(),
            reader: Reader::Person,
        }
    }

    /// Verifies MEDULLA-IDENTITY-R023.3: Wiring: visible-unit filter on the served read path
    // spec: MEDULLA-IDENTITY-R023.3
    #[test]
    fn view_is_narrowed_to_visible_units() {
        let core = GraphCore::new();
        unit(&core, "private", "a", "private");
        unit(&core, "shared", "a", "tenant");
        put(&core, "plain", serde_json::json!({"node_type": "Doc"}));
        let view = Arc::new(core.analysis_snapshot());
        let vars = vec!["n".to_owned()];
        let b = scope_view(view.clone(), &caller("b", "acme"), &vars).unwrap();
        assert_eq!(b.hidden_count, 1);
        assert!(b.view.has_node("shared") && b.view.has_node("plain"));
        assert!(!b.view.has_node("private"));
        let c = scope_view(view, &caller("c", "other"), &vars).unwrap();
        assert!(!c.view.has_node("shared") && !c.view.has_node("private"));
    }

    /// Verifies MEDULLA-IDENTITY-R727.1: the projection hides another tenant's node, whichever
    /// form of the tenant the node is stamped with, and leaves an unstamped node alone.
    // spec: MEDULLA-IDENTITY-R727.1
    #[test]
    fn foreign_tenant_nodes_are_hidden_from_a_reader_of_another_tenant() {
        let core = GraphCore::new();
        put(&core, "mine", serde_json::json!({"tenant": "acme"}));
        let scope = medulla_types::tenant_identity::tenant_scope_of("acme");
        put(&core, "mine-scoped", serde_json::json!({"tenant": scope}));
        put(&core, "theirs", serde_json::json!({"tenant": "other"}));
        put(&core, "unstamped", serde_json::json!({"node_type": "Doc"}));
        let mut view = core.analysis_snapshot();
        let reach = tenant_reach(&view, "acme");
        let hidden = foreign_tenant_nodes(&view, "acme", &reach);
        assert_eq!(hidden, BTreeSet::from(["theirs".to_owned()]));
        remove_nodes(&mut view, &hidden);
        assert!(view.has_node("mine") && view.has_node("mine-scoped"));
        assert!(view.has_node("unstamped") && !view.has_node("theirs"));
    }

    // spec: MEDULLA-IDENTITY-R760.9
    /// A transaction reads its own writes, and a write under the id of a hidden row brings neither
    /// the row nor its links into the view.
    #[test]
    fn a_write_over_a_hidden_row_shows_nothing_of_it() {
        let core = GraphCore::new();
        for id in ["mine", "hidden"] {
            put(&core, id, serde_json::json!({"node_type": "Doc", "of": id}));
        }
        let link = rmp_serde::to_vec_named(&serde_json::json!({"relationship": "ABOUT"})).unwrap();
        core.add_edge("hidden".into(), "mine".into(), link).unwrap();
        let row = |of: &str| {
            rmp_serde::to_vec_named(&serde_json::json!({"node_type": "Doc", "of": of})).unwrap()
        };
        let narrow = |view: &mut GraphView| {
            let marked: BTreeSet<String> = nodes_with(view, b"of")
                .filter(|(_, map)| text(map, "of") == Some("hidden"))
                .map(|(id, _)| id.clone())
                .collect();
            remove_nodes(view, &marked);
        };
        let mut view = core.analysis_snapshot();
        overlay_own_writes(&mut view, narrow, |view| {
            view.overlay_add_node("hidden".into(), row("staged"));
            view.overlay_add_node("staged".into(), row("staged"));
        });
        assert!(view.has_node("mine") && view.has_node("staged"));
        assert!(!view.has_node("hidden"));
        assert!(view.edge_properties.is_empty());
        #[cfg(feature = "result-cache")]
        assert!(view.projection_scope.is_none());
    }

    /// Verifies MEDULLA-IDENTITY-R610.4: Refusal: unscopable read query
    // spec: MEDULLA-IDENTITY-R610.4
    #[test]
    fn plan_without_variable_is_unscopable() {
        let view = Arc::new(GraphCore::new().analysis_snapshot());
        let refused = scope_view(view, &caller("a", "acme"), &[]).err().unwrap();
        assert_eq!(refused.code(), "QUERY_UNSCOPABLE");
    }

    /// Verifies MEDULLA-IDENTITY-R023.4: Refusal: point read outside scope
    // spec: MEDULLA-IDENTITY-R023.4
    #[test]
    fn hidden_unit_point_read_names_id_only() {
        let core = GraphCore::new();
        unit(&core, "private", "a", "private");
        let blob = core.get_node_properties("private").unwrap();
        let context = crate::authority_context::VerifiedRequestContext::verified_for_test_in_tenant(
            "b", "acme",
        );
        let reader = GraphReadAuthority::from_verified(
            &context,
            &medulla_isolation::isolation::IsolationLayer::new(),
        )
        .unwrap();
        let refused = UnitReads::new(&RowReads::new(&core, &reader))
            .check("private", &blob)
            .unwrap_err();
        assert_eq!(refused.to_string(), "UNIT_OUT_OF_SCOPE: private");
    }

    /// Verifies MEDULLA-IDENTITY-R726: ownership is keyed by (tenant, principal)
    // spec: MEDULLA-IDENTITY-R726
    #[test]
    fn same_principal_id_in_two_tenants_sees_only_its_own_units() {
        let core = GraphCore::new();
        for (id, tenant) in [("acme-private", "acme"), ("other-private", "other")] {
            put(
                &core,
                id,
                serde_json::json!({
                    "node_type": "KnowledgeUnit", "owner": "ann", "owner_tenant": tenant,
                    "version": 1, "share_scope": "private",
                }),
            );
        }
        let view = Arc::new(core.analysis_snapshot());
        let vars = vec!["n".to_owned()];
        for (tenant, own, foreign) in [
            ("acme", "acme-private", "other-private"),
            ("other", "other-private", "acme-private"),
        ] {
            let scoped = scope_view(view.clone(), &caller("ann", tenant), &vars).unwrap();
            assert!(scoped.view.has_node(own), "{tenant} sees its own unit");
            assert!(
                !scoped.view.has_node(foreign),
                "{tenant} must not see {foreign}"
            );
            let scan = scan_units(&view, &caller("ann", tenant));
            assert_eq!(scan.visible, [own]);
        }
    }

    /// Verifies MEDULLA-TYPED-PACKS-R652.6: a marked node is redacted for a caller who
    /// lacks the marking and read in full by a holder.
    // spec: MEDULLA-TYPED-PACKS-R652.6
    #[test]
    fn marked_node_is_redacted_for_a_non_holder() {
        let core = GraphCore::new();
        put(
            &core,
            "marked",
            serde_json::json!({"type": "Column", "_markings": ["pii"]}),
        );
        put(&core, "plain", serde_json::json!({"type": "Column"}));
        let view = Arc::new(core.analysis_snapshot());
        let vars = vec!["n".to_owned()];
        let mut holder = caller("a", "acme");
        holder.held_markings.insert("pii".to_owned());
        let held = scope_view(view.clone(), &holder, &vars).unwrap();
        assert_eq!(
            held.view.node_row_object("marked").unwrap()["type"],
            "Column"
        );
        let denied = scope_view(view, &caller("b", "acme"), &vars).unwrap();
        let redacted = denied.view.node_row_object("marked").unwrap();
        let notice = serde_json::json!({(medulla_graph_core::rls::REDACTED_KEY): true, (medulla_graph_core::rls::MISSING_MARKINGS_KEY): ["pii"]});
        assert_eq!(serde_json::Value::Object(redacted), notice);
        assert_eq!(
            denied.view.node_row_object("plain").unwrap()["type"],
            "Column"
        );
    }
}
