//! Who reads the catalog of a connector: each member of its tenant, by every way of asking, and
//! nobody else (MEDULLA-TYPED-PACKS-R106.29).

use std::collections::{BTreeMap, BTreeSet};

use medulla_catalog_types::catalog_read::CatalogReadOp;
use medulla_identity_core_types::acl::{Grant, GrantEffect, RbacAction, ResourceSelector};
use medulla_method_contract::contract::BoundedVec;
use medulla_protocol_types::protocol::{CypherMode, Method};
use medulla_types::tenant_identity::same_tenant;

use super::agent_library_projection::{member_role, register, MEMBER};
use super::catalog::{describe, served, statement, tools, work, GRAPH};
use medulla_handler_admin_test_harness::connector_pack_served::{
    bind, build_pack, imported, Served, ADMIN, TENANT,
};
use medulla_protocol_contracts::support_04::Response;

const CONNECTOR: &str = "files";
const TOOL: &str = "list";
const FOREIGN: &str = "tenant-of-somebody-else";

/// The ways to ask for the assets of a connector.
fn ways() -> BTreeMap<&'static str, Method> {
    let asset = "urn:arbora:asset:files:";
    let browse = CatalogReadOp::Browse {
        kind: None,
        owner: None,
        limit: None,
        cursor: None,
    };
    BTreeMap::from([
        (
            "SPARQL",
            Method::Sparql {
                query: format!(
                    "SELECT DISTINCT ?s WHERE {{ ?s ?p ?o FILTER(STRSTARTS(STR(?s), '{asset}')) }}"
                ),
                base_iri: String::new(),
                type_convention: String::new(),
                explain: false,
                requires_packs: Vec::new(),
                latency_class: Default::default(),
                graph_media_type: None,
                default_graph_uris: Vec::new(),
                named_graph_uris: Vec::new(),
                graph: None,
            },
        ),
        (
            "Cypher",
            Method::CypherQuery {
                query: format!("MATCH (n) WHERE n.id STARTS WITH '<{asset}' RETURN n.id"),
                mode: CypherMode::Read,
                view: None,
            },
        ),
        (
            "UQL",
            Method::Uql {
                text: "MATCH ()".to_string(),
                params: BTreeMap::new(),
                prepare: false,
                foreign_executions: BoundedVec::new(Vec::new()).unwrap(),
                budget: None,
            },
        ),
        (
            "browse",
            Method::CatalogRead {
                op: Box::new(browse),
            },
        ),
    ])
}

/// Whether an answer names an asset of the connector.
fn names_it(answer: &Response) -> bool {
    let bytes = rmp_serde::to_vec_named(answer).unwrap();
    let asset = b"urn:arbora:asset:files:";
    bytes.windows(asset.len()).any(|part| part == asset)
}

async fn asked(served: &Served, tenant: &str, reader: &str) -> BTreeSet<&'static str> {
    let mut seen = BTreeSet::new();
    for (way, method) in ways() {
        let key = format!("read:{tenant}:{reader}:{way}");
        let answer = served
            .call_as_tenant_on(GRAPH, tenant, reader, &["*"], &key, method)
            .await;
        // A refusal says nothing about the rows. Only another tenant is refused.
        assert_eq!(
            answer.error.is_some(),
            tenant != TENANT,
            "{reader}: {way}: {answer:?}"
        );
        if names_it(&answer) {
            seen.insert(way);
        }
    }
    seen
}

async fn described() -> (Served, medulla_kernel::crypto::TestEnvReadGuard) {
    let (served, guard) = served().await;
    bind(&served, CONNECTOR, ADMIN).await;
    let pack = build_pack(CONNECTOR, &tools(CONNECTOR));
    imported(&served, &pack, None).await;
    describe(&served, "describe", vec![statement(&pack.0)]).await;
    work(&served).await;
    register(&served, MEMBER, vec![member_role()]).await;
    served.state.write().await.isolation.add_grant(Grant {
        role: member_role(),
        resource: ResourceSelector::Graph(GRAPH.to_string()),
        action: RbacAction::Read,
        effect: GrantEffect::Allow,
    });
    (served, guard)
}

// spec: MEDULLA-TYPED-PACKS-R106.29
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_member_reads_the_catalog_that_the_host_described_by_every_way() {
    let (served, _guard) = described().await;
    let all: BTreeSet<&str> = ways().into_keys().collect();
    assert_eq!(asked(&served, TENANT, ADMIN).await, all, "the host");
    assert_eq!(asked(&served, TENANT, MEMBER).await, all, "a member");
    assert!(asked(&served, FOREIGN, MEMBER).await.is_empty());

    // The rows say it themselves: the tenant's, shared with it, and nobody's own.
    let core = {
        let state = served.state.read().await;
        state.registry.get(GRAPH).expect("the graph").core.clone()
    };
    let mut assets = 0;
    for (id, row) in core.snapshot().nodes {
        if !id.starts_with("<urn:arbora:asset:") {
            continue;
        }
        let row = medulla_types::msgpack::decode_property_value(&row).unwrap();
        assert_eq!(row["_shared_scope"], "org", "{id}");
        let of = row["tenant"].as_str().unwrap_or_default();
        assert!(same_tenant(of, TENANT), "{id}: {row}");
        assert!(row.get("_owner_id").is_none(), "{id}");
        assets += 1;
    }
    assert!(assets >= 3, "{assets}");
}

/// Reading is all a member may do with it.
// spec: MEDULLA-TYPED-PACKS-R106.29
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_member_neither_changes_nor_shares_a_row_of_the_catalog() {
    let (served, _guard) = described().await;
    let core = {
        let state = served.state.read().await;
        state.registry.get(GRAPH).expect("the graph").core.clone()
    };
    let nodes = core.snapshot().nodes;
    let mut assets = nodes
        .iter()
        .filter(|(id, _)| id.starts_with("<urn:arbora:asset:"));
    let (node, _) = assets.find(|(id, _)| id.contains(TOOL)).expect("the tool");
    let node = node.clone();
    let before = core.get_node_properties(&node).expect("the tool");
    let mut row = medulla_types::msgpack::decode_property_value(&before).unwrap();
    row["_grants"] = serde_json::json!(["somebody"]);
    let writes = [
        Method::AddNode {
            node_id: node.clone(),
            properties_msgpack: rmp_serde::to_vec_named(&row).unwrap(),
        },
        Method::RemoveNode {
            node_id: node.clone(),
        },
        Method::ApplyMutation {
            event_type: "TRIPLE_INSERT".into(),
            query: format!("INSERT DATA {{ {node} <urn:x:shared> \"one\" }}"),
            idempotency_key: None,
        },
    ];
    for (at, method) in writes.into_iter().enumerate() {
        let key = format!("write:{at}");
        let answer = served
            .call_as_tenant_on(GRAPH, TENANT, MEMBER, &["*"], &key, method)
            .await;
        assert!(answer.error.is_some(), "{at}: {answer:?}");
    }
    assert_eq!(core.get_node_properties(&node).unwrap(), before);
}
