//! The rows a principal keeps to itself (MEDULLA-IDENTITY-R023.2, R023.8).
//!
//! The row rules know the agent that carries a request. A knowledge unit and a record of principal
//! metadata belong to the principal the agent carries it for, and one agent may carry several. The
//! one answer for a copy of a graph and for a single row is [`kept_from`].

use std::collections::{BTreeMap, BTreeSet, HashSet};

use medulla_graph_core::graph::{props_carry_label, GraphView};
use medulla_graph_core::rls::{KeptFor, Reader, KEPT_FOR_KEY};
use medulla_identity_core_types_relations::segment::{
    owner_or_matching_scope, KnowledgeUnit, ShareScope, UnitPrincipal,
};
use serde_json::{Map, Value};

/// The label of a principal-owned knowledge unit node.
pub const KNOWLEDGE_UNIT_LABEL: &str = "KnowledgeUnit";
/// The label of a metadata record its owner may share.
const PREFERENCE_LABEL: &str = "Preference";
/// The typed principal metadata labels (MEDULLA-IDENTITY-R023.8).
pub const METADATA_LABELS: [&str; 3] = [PREFERENCE_LABEL, "ClientMetadata", "InteractionNetwork"];
/// The node key naming the tenant of the owner of such a row.
pub const OWNER_TENANT_KEY: &str = "owner_tenant";
/// The prefix of the id of the node that stands for a principal.
pub const PRINCIPAL_NODE_PREFIX: &str = "principal:";

/// The verified principal a request reads for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReadPrincipal {
    id: String,
    persistence_id: String,
    tenant: String,
    reader: Reader,
}

impl ReadPrincipal {
    /// `persistence_id` is the hashed form of `id`, which metadata records name their owner by.
    /// `reader` says whether the person reads or one of the agents.
    pub fn new(id: &str, persistence_id: String, tenant: &str, reader: Reader) -> Self {
        Self {
            id: id.to_owned(),
            persistence_id,
            tenant: tenant.to_owned(),
            reader,
        }
    }
}

fn text<'a>(row: &'a Map<String, Value>, key: &str) -> Option<&'a str> {
    row.get(key).and_then(Value::as_str)
}

/// Whether the row carries `label` in any way the engine reads a label.
pub fn is_label(row: &Map<String, Value>, label: &str) -> bool {
    props_carry_label(row, label)
}

/// Whether the stored row names one of the labels or an agent it is kept for, in one pass and
/// without decoding it.
fn mentions_a_label(blob: &[u8]) -> bool {
    blob.iter().enumerate().any(|(at, byte)| {
        matches!(byte, b'K' | b'P' | b'C' | b'I' | b'_')
            && [KNOWLEDGE_UNIT_LABEL, KEPT_FOR_KEY]
                .into_iter()
                .chain(METADATA_LABELS)
                .any(|label| blob[at..].starts_with(label.as_bytes()))
    })
}

/// A `KnowledgeUnit` node and its owner as the visibility rules see them; `None` for any other row
/// and for a unit whose owner or sharing can not be read.
pub fn node_unit(id: &str, row: &Map<String, Value>) -> Option<(KnowledgeUnit, UnitPrincipal)> {
    if !is_label(row, KNOWLEDGE_UNIT_LABEL) {
        return None;
    }
    let owner = text(row, "owner")?.to_owned();
    let share_scope: ShareScope = serde_json::from_value(row.get("share_scope")?.clone()).ok()?;
    let access_labels: BTreeSet<String> = row
        .get("access_labels")
        .and_then(Value::as_array)
        .map(|labels| {
            labels
                .iter()
                .filter_map(|label| label.as_str().map(str::to_owned))
                .collect()
        })
        .unwrap_or_default();
    let unit = KnowledgeUnit {
        id: id.to_owned(),
        owner: owner.clone(),
        version: row.get("version").and_then(Value::as_u64).unwrap_or(1),
        supersedes: text(row, "supersedes").map(str::to_owned),
        access_labels,
        share_scope,
    };
    let owner = UnitPrincipal {
        id: owner,
        // Units live in one graph, so owner and reader share the placement.
        placement: String::new(),
        tenant: text(row, OWNER_TENANT_KEY).unwrap_or_default().to_owned(),
    };
    Some((unit, owner))
}

/// Whether the row `id` belongs to a principal that does not share it with the reader. Any row
/// that is neither a knowledge unit nor principal metadata belongs to none. A row kept for one
/// agent is kept from every other one, and from a reader nobody names.
///
/// `reader` is absent for work that knows no principal; it reads only what is shared. A unit whose
/// owner or sharing can not be read is kept from everybody but `agent` as the owner of the row.
pub fn kept_from(
    id: &str,
    row: &Map<String, Value>,
    reader: Option<&ReadPrincipal>,
    agent: &str,
) -> bool {
    if !reader
        .map_or(&Reader::Unknown, |reader| &reader.reader)
        .sees(KeptFor::of(row).as_ref())
    {
        return true;
    }
    if is_label(row, KNOWLEDGE_UNIT_LABEL) && unit_is_kept(id, row, reader, agent) {
        return true;
    }
    let Some(label) = METADATA_LABELS
        .into_iter()
        .find(|label| is_label(row, label))
    else {
        return false;
    };
    let owner_tenant = text(row, OWNER_TENANT_KEY).unwrap_or_default();
    // A record holds the hashed identity of its owner and its tenant scope
    // (MEDULLA-IDENTITY-R023.10). Ownership is the pair: the same principal id in another tenant
    // is a different owner.
    let same_tenant = reader.is_some_and(|reader| {
        !reader.tenant.is_empty()
            && owner_tenant == medulla_types::tenant_identity::tenant_scope_of(&reader.tenant)
    });
    let owned = same_tenant
        && reader.is_some_and(|reader| {
            !reader.id.is_empty() && text(row, "owner") == Some(reader.persistence_id.as_str())
        });
    let shared = label == PREFERENCE_LABEL
        && match text(row, "share") {
            Some("placement") => true,
            Some("tenant") => same_tenant || reader.is_none(),
            _ => false,
        };
    !owned && !shared
}

/// The agent the row rules hold as the owner of the row.
#[cfg(feature = "security")]
fn row_owner(row: &Map<String, Value>) -> Option<&str> {
    use medulla_graph_core::rls::{RLS_OWNER_ID_KEY, RLS_OWNER_KEY};
    text(row, RLS_OWNER_KEY).or_else(|| text(row, RLS_OWNER_ID_KEY))
}

/// Without the `security` feature no row has an owner.
#[cfg(not(feature = "security"))]
fn row_owner(_row: &Map<String, Value>) -> Option<&str> {
    None
}

fn unit_is_kept(
    id: &str,
    row: &Map<String, Value>,
    reader: Option<&ReadPrincipal>,
    agent: &str,
) -> bool {
    let Some((unit, owner)) = node_unit(id, row) else {
        return agent.is_empty() || row_owner(row) != Some(agent);
    };
    let Some(reader) = reader else {
        return unit.share_scope == ShareScope::Private;
    };
    let reader = UnitPrincipal {
        id: reader.id.clone(),
        placement: owner.placement.clone(),
        tenant: reader.tenant.clone(),
    };
    let owners = BTreeMap::from([(unit.id.clone(), owner)]);
    !owner_or_matching_scope(&reader, &unit, &owners)
}

/// [`kept_from`] for a stored row. `reader` is asked only for a row that may belong to a principal.
///
/// A row that does not decode is not kept here: it names no owner and no visibility, so the row
/// rules, which every caller asks first, already close it to everybody but `System`.
pub fn blob_kept_from(
    id: &str,
    blob: &[u8],
    reader: impl FnOnce() -> Option<ReadPrincipal>,
    agent: &str,
) -> bool {
    mentions_a_label(blob)
        && medulla_types::msgpack::decode_property_object(blob)
            .is_ok_and(|row| kept_from(id, &row, reader().as_ref(), agent))
}

/// Remove from `view` every row kept for one agent, for a copy that others read later.
pub fn remove_rows_of_agents(view: &mut GraphView) {
    let kept: HashSet<String> = view
        .node_properties
        .iter()
        .filter(|(_, blob)| !Reader::Unknown.sees_blob(blob))
        .map(|(id, _)| id.clone())
        .collect();
    remove_nodes(view, &kept);
}

/// Remove the nodes `kept` from `view`, with their edges.
fn remove_nodes(view: &mut GraphView, kept: &HashSet<String>) {
    if kept.is_empty() {
        return;
    }
    for id in kept {
        if let Some(index) = view.node_map.remove(id) {
            view.graph.remove_node(index);
        }
        view.node_properties.remove(id);
    }
    view.edge_properties
        .retain(|(source, target), _| !kept.contains(source) && !kept.contains(target));
}

/// Remove from `view` every row a principal keeps from the reader, and count the knowledge units
/// among them for the read audit (MEDULLA-IDENTITY-R023.5).
pub fn remove_kept_rows(view: &mut GraphView, reader: Option<&ReadPrincipal>, agent: &str) {
    let mut units = 0;
    let mut kept: HashSet<String> = HashSet::new();
    for (id, blob) in &view.node_properties {
        if !mentions_a_label(blob) {
            continue;
        }
        let Some(row) = view.node_row_object(id) else {
            continue;
        };
        if kept_from(id, &row, reader, agent) {
            units += usize::from(is_label(&row, KNOWLEDGE_UNIT_LABEL));
            kept.insert(id.clone());
        }
    }
    view.hidden_units += units;
    remove_nodes(view, &kept);
    remove_edges_of_unseen_records(view);
}

/// The `InteractionNetwork` record that wrote the edge between two people. The edge repeats the
/// relation and the weight of the record, so it goes with it.
pub fn record_of_edge(source: &str, target: &str, blob: &[u8]) -> Option<String> {
    if !source.starts_with(PRINCIPAL_NODE_PREFIX) || !target.starts_with(PRINCIPAL_NODE_PREFIX) {
        return None;
    }
    let edge = medulla_types::msgpack::decode_property_object(blob).ok()?;
    edge.get("weight_milli")?;
    text(&edge, "record").map(str::to_owned)
}

/// Remove every edge whose record is not in `view`.
fn remove_edges_of_unseen_records(view: &mut GraphView) {
    let of_unseen = |view: &GraphView, (source, target): (&str, &str), blob: &[u8]| {
        record_of_edge(source, target, blob)
            .is_some_and(|record| !view.node_map.contains_key(&record))
    };
    let changed: Vec<(String, String)> = view
        .edge_properties
        .iter()
        .filter(|((source, target), edges)| {
            edges
                .iter()
                .any(|edge| of_unseen(view, (source, target), edge))
        })
        .map(|(pair, _)| pair.clone())
        .collect();
    for (source, target) in changed {
        let left: Vec<Vec<u8>> = view.edge_properties[&(source.clone(), target.clone())]
            .iter()
            .filter(|edge| !of_unseen(view, (&source, &target), edge))
            .map(|edge| edge.as_ref().clone())
            .collect();
        view.overlay_remove_edge(&source, &target);
        for edge in left {
            view.overlay_add_edge(source.clone(), target.clone(), edge);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use medulla_graph_core::graph::GraphCore;
    use serde_json::json;

    fn put(core: &GraphCore, id: &str, row: Value) {
        core.add_node(id.into(), rmp_serde::to_vec_named(&row).unwrap());
    }

    fn reader(id: &str) -> ReadPrincipal {
        ReadPrincipal::new(id, format!("hash-of-{id}"), "acme", Reader::Person)
    }

    fn left(core: &GraphCore, reader: Option<&ReadPrincipal>, agent: &str) -> (Vec<String>, usize) {
        let mut view = core.analysis_snapshot();
        remove_kept_rows(&mut view, reader, agent);
        let mut ids: Vec<String> = view.node_map.keys().cloned().collect();
        ids.sort();
        (ids, view.hidden_units)
    }

    // spec: MEDULLA-IDENTITY-R023.3
    #[test]
    fn only_the_edge_of_an_interaction_names_a_record() {
        let blob = |row: Value| rmp_serde::to_vec_named(&row).unwrap();
        let (ann, ben) = ("principal:ann", "principal:ben");
        let edge = blob(json!({"type": "knows", "weight_milli": 7, "record": "net"}));
        assert_eq!(record_of_edge(ann, ben, &edge), Some("net".to_owned()));
        assert_eq!(record_of_edge("note", ben, &edge), None);
        let other = blob(json!({"type": "knows", "record": "net"}));
        assert_eq!(record_of_edge(ann, ben, &other), None);
    }

    /// Two principals of one agent: each reads its own rows and what is shared, and a reader
    /// without a principal reads only what is shared.
    // spec: MEDULLA-IDENTITY-R023.2
    #[test]
    fn a_row_is_kept_from_the_other_principal_of_the_same_agent() {
        let core = GraphCore::new();
        let scope = medulla_types::tenant_identity::tenant_scope_of("acme");
        for (id, share) in [("unit", "private"), ("unit-shared", "tenant")] {
            put(
                &core,
                id,
                json!({"type": "KnowledgeUnit", "owner": "ann", "owner_tenant": "acme",
                       "version": 1, "share_scope": share, "_owner_id": "agent"}),
            );
        }
        for (id, label, share) in [
            ("choice", "Preference", "private"),
            ("choice-shared", "Preference", "tenant"),
            ("client", "ClientMetadata", "tenant"),
        ] {
            put(
                &core,
                id,
                json!({"type": label, "owner": "hash-of-ann", "owner_tenant": scope,
                       "share": share, "_owner_id": "agent"}),
            );
        }
        put(
            &core,
            "plain",
            json!({"type": "Doc", "about": "KnowledgeUnit"}),
        );
        // The label counts under every key the engine reads one from.
        for key in [
            json!({"label": "KnowledgeUnit"}),
            json!({"labels": ["KnowledgeUnit"]}),
        ] {
            let mut row = key;
            for (name, value) in [("owner", "ann"), ("owner_tenant", "acme")] {
                row[name] = json!(value);
            }
            row["share_scope"] = json!("private");
            let blob = rmp_serde::to_vec_named(&row).unwrap();
            let kept = |id: &str| blob_kept_from("u", &blob, || Some(reader(id)), "agent");
            assert!(kept("bob") && !kept("ann"), "{row}");
        }
        let (own, none_hidden) = left(&core, Some(&reader("ann")), "agent");
        assert_eq!((own.len(), none_hidden), (6, 0));
        let shared = ["choice-shared", "plain", "unit-shared"].map(str::to_owned);
        assert_eq!(
            left(&core, Some(&reader("bob")), "agent"),
            (shared.to_vec(), 1)
        );
        assert_eq!(left(&core, None, "agent"), (shared.to_vec(), 1));
    }

    /// A unit whose owner or sharing can not be read is open to the owner of the row only.
    // spec: MEDULLA-IDENTITY-R023.2
    #[cfg(feature = "security")]
    #[test]
    fn a_unit_that_can_not_be_read_is_kept_from_everybody_but_its_row_owner() {
        let core = GraphCore::new();
        for (id, row) in [
            ("no-owner", json!({"share_scope": "tenant"})),
            ("no-scope", json!({"owner": "bob"})),
            ("odd-scope", json!({"owner": "bob", "share_scope": "world"})),
        ] {
            let mut row = row;
            row["type"] = json!("KnowledgeUnit");
            row["_owner_id"] = json!("agent");
            put(&core, id, row);
        }
        assert_eq!(left(&core, Some(&reader("bob")), "agent").0.len(), 3);
        assert_eq!(left(&core, Some(&reader("bob")), "other"), (vec![], 3));
        assert_eq!(left(&core, None, ""), (vec![], 3));
    }

    /// A row that does not decode is closed by the row rules, which are asked first.
    // spec: MEDULLA-IDENTITY-R023.2
    #[cfg(feature = "security")]
    #[test]
    fn a_row_that_does_not_decode_is_closed_by_the_row_rules() {
        let mut layer = crate::isolation::IsolationLayer::new();
        layer.register_agent(crate::isolation::AgentIdentity {
            agent_id: "agent".into(),
            role: crate::isolation::AgentRole::Agent,
            teams: Vec::new(),
            roles: Vec::new(),
        });
        let blob = b"\xc1KnowledgeUnit";
        assert!(!blob_kept_from("u", blob, || Some(reader("bob")), "agent"));
        let visibility = medulla_graph_core::rls::row_visibility(blob);
        assert!(!visibility.public && !visibility.tagged);
        assert!(!layer.can_see_row("agent", &visibility));
    }

    /// The edge between two people goes with the record it repeats; another edge of the pair stays.
    // spec: MEDULLA-IDENTITY-R023.8
    #[test]
    fn the_edge_of_an_unseen_network_record_is_gone_too() {
        let core = GraphCore::new();
        for id in ["principal:ann", "principal:cid"] {
            put(&core, id, json!({"type": "Person"}));
        }
        put(
            &core,
            "network",
            json!({"type": "InteractionNetwork", "owner": "hash-of-ann",
                   "owner_tenant": medulla_types::tenant_identity::tenant_scope_of("acme")}),
        );
        for edge in [
            json!({"type": "trusts", "weight_milli": 750, "record": "network"}),
            json!({"type": "knows"}),
        ] {
            core.add_edge(
                "principal:ann".into(),
                "principal:cid".into(),
                rmp_serde::to_vec_named(&edge).unwrap(),
            )
            .unwrap();
        }
        let edges = |reader: &ReadPrincipal| {
            let mut view = core.analysis_snapshot();
            remove_kept_rows(&mut view, Some(reader), "agent");
            (
                view.graph.edge_count(),
                view.edge_properties.values().map(Vec::len).sum::<usize>(),
            )
        };
        assert_eq!(edges(&reader("ann")), (2, 2));
        assert_eq!(edges(&reader("bob")), (1, 1));
    }
}
