//! Test support: graphs over every rule that hides a row or its content, and their readers.

use std::sync::Arc;

use medulla_graph_core::graph::GraphCore;
use medulla_identity_core_types::acl::{AgentIdentity, AgentRole};
use medulla_isolation::isolation::IsolationLayer;
use serde_json::{json, Map, Value};

use crate::authority_context::VerifiedRequestContext;
use crate::carrier::GraphReadAuthority;

/// A small deterministic source of choices, so a failure names its graph by the seed.
struct Choices(u64);

impl Choices {
    fn below(&mut self, bound: usize) -> usize {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        usize::try_from(self.0 >> 33).unwrap() % bound
    }

    fn of<'v>(&mut self, values: &'v [Value]) -> &'v Value {
        &values[self.below(values.len())]
    }

    fn one_in(&mut self, parts: usize) -> bool {
        self.below(parts) == 0
    }
}

/// A row as it is stored.
pub fn blob(row: &Value) -> Vec<u8> {
    rmp_serde::to_vec_named(row).unwrap()
}

/// The keys the rules read, each with the values that change an answer.
fn right_keys() -> Vec<(&'static str, Vec<Value>)> {
    let owners = vec![json!("alice"), json!("bob"), json!("etl")];
    let scope = medulla_types::tenant_identity::tenant_scope_of("acme");
    vec![
        ("_owner_id", owners.clone()),
        ("_owner", owners),
        (
            "_shared_scope",
            vec![json!("private"), json!("public"), json!("odd")],
        ),
        ("_visibility", vec![json!("private"), json!("public")]),
        ("_grants", vec![json!(["alice"]), json!(["bob"]), json!([])]),
        ("_schema", vec![json!(true)]),
        (
            "tenant",
            vec![
                json!("acme"),
                json!(scope),
                json!("parent"),
                json!("other"),
                json!(7),
            ],
        ),
        (
            "_markings",
            vec![json!(["pii"]), json!(["pii", "gold"]), json!([]), json!(3)],
        ),
        ("source_access_public", vec![json!(true), json!(false)]),
        (
            "source_access_read_roles",
            vec![json!(["group:g"]), json!(["group:h"])],
        ),
        ("source_access_markings", vec![json!(["pii"])]),
        ("_brought_in_by", vec![json!("etl"), json!("bob")]),
        (
            medulla_graph_core::rls::KEPT_FOR_KEY,
            vec![
                json!("agent:alice"),
                json!("agent:bob"),
                json!("person"),
                json!(7),
            ],
        ),
        (
            medulla_graph_core::rls::RLS_GRANT_RIGHTS_KEY,
            vec![json!({"alice": "write"}), json!({"bob": "odd"})],
        ),
    ]
}

/// A row of one of the kinds the rules tell apart.
fn body(choices: &mut Choices, n: usize) -> Map<String, Value> {
    let owner = ["principal:alice", "principal:bob"][choices.below(2)];
    let owner_scope = crate::mutation_batch::identity_metadata::principal_persistence_id(owner);
    let tenants = [json!("acme"), json!("other"), json!("tenant-shared")];
    let tenant_scopes = [
        json!(medulla_types::tenant_identity::tenant_scope_of("acme")),
        json!("other"),
    ];
    let row = match choices.below(9) {
        0 => json!({"type": "KnowledgeUnit", "owner": owner, "version": choices.below(3),
            "share_scope": choices.of(&[json!("private"), json!("placement"), json!("tenant"), json!("odd")]),
            "supersedes": format!("node-{}", choices.below(n + 1)),
            "owner_tenant": choices.of(&tenants)}),
        1 => {
            json!({"type": "Preference", "owner": owner_scope, "owner_tenant": choices.of(&tenant_scopes),
            "share": choices.of(&[json!("placement"), json!("tenant"), json!("private")])})
        }
        2 => json!({"type": "ClientMetadata", "owner": owner_scope,
            "owner_tenant": choices.of(&tenant_scopes)}),
        3 => {
            json!({"type": "KnowledgeAtom", "chunk": 1, "piece_of": format!("node-{}", choices.below(n + 1)),
            "piece_version": choices.of(&[json!("1"), json!("2")])})
        }
        4 => json!({"type": "Doc", "about": "a KnowledgeUnit and a Preference"}),
        _ => json!({"type": "Doc", "text_version": choices.of(&[json!("1"), json!("2")])}),
    };
    let Value::Object(row) = row else {
        unreachable!("every kind is an object")
    };
    row
}

/// A graph over every rule that hides a row or its content: owner, grants, tenant and tenant
/// tree, source groups, stewardships, markings, text pieces, knowledge units and the metadata of
/// principals.
pub fn random_graph(seed: u64) -> Arc<GraphCore> {
    let mut choices = Choices(seed);
    let core = GraphCore::new();
    let rights = right_keys();
    let marked = !choices.one_in(3);
    for n in 0..60 {
        let mut row = body(&mut choices, n);
        for (key, values) in &rights {
            if choices.one_in(6) && (marked || !key.ends_with("markings")) {
                row.insert((*key).to_string(), choices.of(values).clone());
            }
        }
        let mut bytes = blob(&Value::Object(row));
        if choices.one_in(40) {
            bytes.truncate(3);
        }
        core.add_node(format!("node-{n}"), bytes);
    }
    if choices.one_in(2) {
        core.add_node(
            "link".into(),
            blob(
                &json!({"node_type": "TenantParent", "tenant": "acme", "parent": "parent",
                "shared": true}),
            ),
        );
    }
    core.add_node(
        "source_group:g".into(),
        blob(&json!({"group_id": "g", "members": ["alice"], "_brought_in_by": "etl"})),
    );
    core.add_node(
        "steward".into(),
        blob(
            &json!({"type": "cat:StewardshipAssignment", "scope_kind": "asset",
            "scope_id": format!("node-{}", choices.below(60)), "role": "steward",
            "principal": "alice"}),
        ),
    );
    for _ in 0..120 {
        let (from, to) = (choices.below(60), choices.below(60));
        core.add_edge(
            format!("node-{from}"),
            format!("node-{to}"),
            blob(&json!({"relationship": "REL", "n": from})),
        )
        .unwrap();
    }
    // An edge between two people goes with the record it was made from.
    for (from, to) in [("alice", "bob"), ("bob", "alice")] {
        let record = format!("node-{}", choices.below(60));
        core.add_node(
            format!("principal:{from}"),
            blob(&json!({"type": "Person"})),
        );
        core.add_node(format!("principal:{to}"), blob(&json!({"type": "Person"})));
        core.add_edge(
            format!("principal:{from}"),
            format!("principal:{to}"),
            blob(&json!({"relationship": "KNOWS", "weight_milli": 5, "record": record})),
        )
        .unwrap();
    }
    core.mark_dirty();
    Arc::new(core)
}

/// The authority of `agent` of the tenant `acme`; `etl` is a `System` identity. The person
/// `alice` reads as `alice/person`, her agent as `alice/run` and a run that names no agent as
/// `alice/unnamed`: one actor and one principal, and three readers of the rows kept for one agent.
pub fn authority(agent: &str, scopes: &[&str]) -> GraphReadAuthority {
    let (agent, reader) = agent.split_once('/').unwrap_or((agent, ""));
    let mut context = VerifiedRequestContext::verified_for_test_with_scopes(agent, "acme", scopes);
    if !reader.is_empty() {
        let mut claims = context.claims().clone();
        claims.principal = agent.to_string();
        context = VerifiedRequestContext::from_verified_claims(claims, format!("test:{agent}"));
    }
    if reader != "person" && !reader.is_empty() {
        let named = (reader == "run").then(|| agent.to_string());
        let scopes = scopes.iter().map(|scope| (*scope).to_string()).collect();
        context = context
            .acting_under_delegation(agent, Vec::new(), scopes, Some("run-1".to_string()), named)
            .unwrap();
    }
    let mut isolation = IsolationLayer::new();
    for (agent_id, role) in [
        ("alice", AgentRole::Agent),
        ("bob", AgentRole::Agent),
        ("etl", AgentRole::System),
    ] {
        isolation.register_agent(AgentIdentity {
            agent_id: agent_id.to_string(),
            role,
            teams: Vec::new(),
            roles: Vec::new(),
        });
    }
    GraphReadAuthority::from_verified(&context, &isolation).unwrap()
}
