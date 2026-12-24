//! What a decision reads of the rows of a graph (MEDULLA-IDENTITY-R944).

use super::*;
use medulla_graph_core::graph::GraphCore;
use medulla_h_decide_base::decide::{stat_support, topology_read};
use medulla_identity_core_types::acl::{
    AgentIdentity, AgentRole, Grant, GrantEffect, RbacAction, ResourceSelector, Role,
};
use serde_json::{json, Value};

const GRAPH: &str = "kg-decide-sight";
const OPEN: &str = "open";
const MARKED: &str = "marked";
const HIDDEN: [&str; 2] = ["private", "foreign"];

async fn graph(h: &Harness) {
    let mut guard = h.state.write().await;
    guard
        .registry
        .create_graph(
            GRAPH,
            medulla_protocol_types_result_contract::support_04::GraphType::Global,
            None,
        )
        .unwrap();
    let core = guard.registry.get(GRAPH).unwrap().core.clone();
    for (id, access) in [
        (OPEN, json!({"_shared_scope": "org"})),
        (
            MARKED,
            json!({"_shared_scope": "org", "_markings": ["secret"]}),
        ),
        (
            "private",
            json!({"_owner_id": "somebody", "_shared_scope": "private"}),
        ),
        (
            "foreign",
            json!({"_shared_scope": "org", "tenant": "tenant-other"}),
        ),
    ] {
        let mut row = access;
        row["type"] = json!("Fact");
        row["text"] = json!(id);
        core.add_node(id.to_string(), rmp_serde::to_vec_named(&row).unwrap());
    }
}

fn text(blob: &[u8]) -> Option<Value> {
    let row: Value = rmp_serde::from_slice(blob).unwrap();
    row.get("text").cloned()
}

/// Whoever decides, for the holder of the marking too: the row it may read is there, a marked
/// one tells its id at most, a private one of somebody else and one of another tenant are absent.
// spec: MEDULLA-IDENTITY-R944
#[tokio::test]
async fn a_decision_reads_no_hidden_marked_or_foreign_row() {
    let mut isolation = medulla_isolation::isolation::IsolationLayer::new();
    for agent in ["decider", "holder"] {
        isolation.register_agent(AgentIdentity {
            agent_id: agent.into(),
            role: AgentRole::Agent,
            teams: Vec::new(),
            roles: vec!["reader".into()],
        });
    }
    isolation.add_role(Role::new("reader"));
    isolation.add_grant(Grant {
        role: "reader".into(),
        resource: ResourceSelector::Graph(GRAPH.into()),
        action: RbacAction::Read,
        effect: GrantEffect::Allow,
    });
    let h = Harness::with_isolation(isolation).await;
    graph(&h).await;
    let holder = VerifiedRequestContext::verified_for_test_with_scopes(
        "holder",
        TENANT,
        &["*", "marking:secret"],
    );
    for caller in [verified(), holder] {
        let core: Arc<GraphCore> = topology_read::rows_core(&h.state, GRAPH, &caller)
            .await
            .unwrap();
        let of_core = |id: &str| core.get_node_properties(id).and_then(|blob| text(&blob));
        assert_eq!(of_core(OPEN), Some(json!(OPEN)));
        assert_eq!(of_core(MARKED), None);

        let view = stat_support::filtered_view(&h.state, &caller, GRAPH)
            .await
            .unwrap();
        let of_view = |id: &str| {
            let blob = view.node_properties.get(id)?;
            text(blob)
        };
        assert_eq!(of_view(OPEN), Some(json!(OPEN)));
        assert_eq!(of_view(MARKED), None);
        for id in HIDDEN {
            assert!(!core.has_node(id), "{id}");
            assert!(!view.node_properties.contains_key(id), "{id}");
        }
    }
}
