use std::collections::BTreeSet;
use std::sync::Arc;

use medulla_graph_core::graph::{GraphCore, GraphRows};
use medulla_identity_core_types::acl::{AgentIdentity, AgentRole};
use medulla_isolation::isolation::IsolationLayer;
use serde_json::{json, Map, Value};

use super::SeenRows;
use crate::caller_rows::{seen_rows, StatementCaller};
use crate::carrier::GraphReadAuthority;
use medulla_server_request_identity::authority_context::VerifiedRequestContext;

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

fn blob(row: &Value) -> Vec<u8> {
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
fn random_graph(seed: u64) -> Arc<GraphCore> {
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
    core.mark_dirty();
    Arc::new(core)
}

fn authority(agent: &str, scopes: &[&str]) -> GraphReadAuthority {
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
    GraphReadAuthority::from_verified(
        &VerifiedRequestContext::verified_for_test_with_scopes(agent, "acme", scopes),
        &isolation,
    )
    .unwrap()
}

/// The rows of `ids` and their edges as `rows` gives them.
fn picture(rows: &dyn GraphRows, ids: &BTreeSet<String>) -> Vec<String> {
    let sorted = |mut others: Vec<String>| {
        others.sort_unstable();
        others
    };
    let mut lines = Vec::new();
    for id in ids {
        lines.push(format!(
            "{id} {} {:?} out {:?} in {:?}",
            rows.has_node(id),
            rows.node_properties(id),
            sorted(rows.successors(id)),
            sorted(rows.predecessors(id)),
        ));
        lines.extend(
            ids.iter()
                .map(|other| rows.edge_properties(id, other))
                .filter(|edges| !edges.is_empty())
                .map(|edges| format!("{id} edges {edges:?}")),
        );
    }
    for label in ["Doc", "KnowledgeUnit", "Preference"] {
        let mut named = rows.nodes_by_label(label);
        named.sort_unstable();
        lines.push(format!("{label} {named:?}"));
    }
    lines
}

/// A reader that is no `System` identity sees of every row, alone, what it sees of all of them.
// spec: MEDULLA-IDENTITY-R760.22
#[test]
fn a_row_judged_alone_is_seen_as_in_the_whole_graph() {
    let (mut hidden_somewhere, mut seen_somewhere) = (0, 0);
    for seed in 0..120 {
        let core = random_graph(seed);
        let ids: BTreeSet<String> = core.node_ids().into_iter().collect();
        for (agent, scopes) in [
            ("alice", &["kg:read"][..]),
            ("alice", &["kg:read", "marking:pii"][..]),
            ("bob", &["kg:read", "marking:pii", "marking:gold"][..]),
        ] {
            let hidden = authority(agent, scopes).hidden_rows(&core, "g");
            let reader = authority(agent, scopes);
            let seen = SeenRows::of(Some(&reader), &core, "g").unwrap();
            for id in &ids {
                assert_eq!(
                    seen.sees(id),
                    !hidden.contains(id),
                    "seed {seed}, {agent} with {scopes:?}: {id}"
                );
            }
            let caller = StatementCaller::of(Some(&reader), &core, "g", None).unwrap();
            let whole = seen_rows(caller, &core).unwrap();
            assert_eq!(
                picture(&seen, &ids),
                picture(whole.as_ref(), &ids),
                "seed {seed}"
            );
            hidden_somewhere += hidden.len();
            seen_somewhere += ids.len() - hidden.len();
        }
    }
    // Both answers are frequent, so the comparison says something.
    assert!(hidden_somewhere > 1_000 && seen_somewhere > 1_000);
}

/// A `System` identity runs as the engine over rows whose markings it holds, whatever other rows
/// the graph has, and lacks the content of a row whose markings it does not hold.
// spec: MEDULLA-IDENTITY-R760.22
#[test]
fn a_system_identity_is_narrowed_by_the_markings_of_its_own_rows_only() {
    let core = GraphCore::new();
    core.add_node(
        "marked".into(),
        blob(&json!({"type": "Doc", "_markings": ["pii"]})),
    );
    core.add_node(
        "of-alice".into(),
        blob(&json!({"_owner_id": "alice", "_shared_scope": "private", "tenant": "other"})),
    );
    core.mark_dirty();
    let core = Arc::new(core);
    let engine = authority("etl", &["kg:read"]);
    let seen = SeenRows::of(Some(&engine), &core, "g").unwrap();
    assert!(seen.has_node("of-alice") && !seen.has_node("marked"));
    let over = |ids: &[&str]| {
        let ids: Vec<String> = ids.iter().map(|id| (*id).to_string()).collect();
        matches!(seen.caller_over(&ids), StatementCaller::System)
    };
    assert!(over(&["of-alice", "new"]) && !over(&["of-alice", "marked"]));
    assert!(SeenRows::of(None, &core, "g")
        .err()
        .unwrap()
        .starts_with("ACCESS_DENIED"));
}

/// What another principal keeps to itself is hidden from readers and not from the engine: a check
/// that a `System` identity runs counts these rows and their edges, as over the whole graph.
// spec: MEDULLA-IDENTITY-R760.22
#[test]
fn a_system_identity_reads_the_rows_that_a_principal_keeps_to_itself() {
    let core = GraphCore::new();
    let alice =
        crate::mutation_batch::identity_metadata::principal_persistence_id("principal:alice");
    let tenant = medulla_types::tenant_identity::tenant_scope_of("acme");
    for (id, row) in [
        ("doc", json!({"type": "Doc"})),
        (
            "unit",
            json!({"type": "KnowledgeUnit", "owner": "principal:alice", "version": 1,
            "share_scope": "private", "owner_tenant": "acme"}),
        ),
        (
            "preference",
            json!({"type": "Preference", "owner": alice, "owner_tenant": tenant,
            "share": "private"}),
        ),
        (
            "client",
            json!({"type": "ClientMetadata", "owner": alice, "owner_tenant": tenant}),
        ),
        // The engine lacks its marking, which narrows this row and no other.
        ("marked", json!({"type": "Doc", "_markings": ["pii"]})),
    ] {
        core.add_node(id.into(), blob(&row));
    }
    let link = || blob(&json!({"relationship": "REL"}));
    for id in ["unit", "preference", "client"] {
        core.add_edge("doc".into(), id.into(), link()).unwrap();
    }
    core.mark_dirty();
    let core = Arc::new(core);
    let kept: Vec<String> = ["unit", "preference", "client"].map(String::from).to_vec();
    let engine = authority("etl", &["kg:read"]);
    let seen = SeenRows::of(Some(&engine), &core, "g").unwrap();
    assert!(kept.iter().all(|id| seen.sees(id)));
    assert_eq!(seen.successors("doc").len(), 3);
    assert!(matches!(seen.caller_over(&kept), StatementCaller::System));
    let ids: BTreeSet<String> = core.node_ids().into_iter().collect();
    assert_eq!(
        picture(&seen, &ids),
        picture(seen.whole().unwrap().as_ref(), &ids)
    );
    let reader = authority("bob", &["kg:read"]);
    let other = SeenRows::of(Some(&reader), &core, "g").unwrap();
    assert!(!kept.iter().any(|id| other.sees(id)));
}

/// The engine's own identity reads a text piece of a current document, and none of a document
/// that is gone or whose markings it lacks.
// spec: MEDULLA-IDENTITY-R760.22
#[test]
fn a_system_identity_reads_a_piece_with_its_document() {
    let core = GraphCore::new();
    let piece = |document: &str| {
        blob(
            &json!({"type": "KnowledgeAtom", "chunk": 1, "piece_of": document,
            "piece_version": "1"}),
        )
    };
    let open = json!({"type": "Doc", "text_version": "1"});
    core.add_node("open".into(), blob(&open));
    let marked = json!({"type": "Doc", "text_version": "1", "_markings": ["pii"]});
    core.add_node("marked".into(), blob(&marked));
    for document in ["open", "marked", "gone"] {
        core.add_node(format!("piece-of-{document}"), piece(document));
    }
    core.mark_dirty();
    let core = Arc::new(core);
    let engine = authority("etl", &["kg:read"]);
    let seen = SeenRows::of(Some(&engine), &core, "g").unwrap();
    assert!(seen.sees("open") && seen.sees("piece-of-open"));
    for id in ["marked", "piece-of-marked", "piece-of-gone"] {
        assert!(!seen.sees(id), "{id}");
    }
}

/// The rows judged for one question are the ones it names, however large the graph is.
// spec: MEDULLA-IDENTITY-R760.22
#[test]
fn the_rows_judged_follow_the_question_and_not_the_graph() {
    let core = GraphCore::new();
    for n in 0..5_000 {
        core.add_node(
            format!("n{n}"),
            blob(&json!({"type": "Doc", "tenant": "acme", "_owner_id": "alice"})),
        );
    }
    let link = blob(&json!({"relationship": "REL"}));
    core.add_edge("n1".into(), "n2".into(), link).unwrap();
    core.mark_dirty();
    let core = Arc::new(core);
    let reader = authority("alice", &["kg:read"]);
    let seen = SeenRows::of(Some(&reader), &core, "g").unwrap();
    assert_eq!(seen.successors("n1"), ["n2"]);
    assert!(seen.node_properties("n1").is_some() && seen.predecessors("n1").is_empty());
    assert_eq!(seen.judged.borrow().len(), 2);
    assert!(seen.whole.get().is_none());
}
