use std::collections::BTreeSet;
use std::sync::Arc;

use medulla_graph_core::graph::{GraphCore, GraphRows};
use serde_json::json;

use super::SeenRows;
use crate::caller_rows::{seen_rows, StatementCaller};
use crate::ruled_graph::{authority, blob, random_graph};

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
            ("alice/person", &["kg:read"][..]),
            ("alice/run", &["kg:read"][..]),
            ("alice/unnamed", &["kg:read"][..]),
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

/// One actor and one principal on one version of the graph: the person, their agent and a run
/// that names no agent. Each has rows of its own, and no kept view of one is found by another.
// spec: MEDULLA-DECISION-ENGINE-R651.15
#[test]
fn a_person_and_their_agents_get_no_kept_rows_of_each_other() {
    let core = GraphCore::new();
    for (id, kept_for) in [("mine", "agent:alice"), ("other", "agent:bob")] {
        let row = json!({"type": "Doc", "_owner_id": "alice", "_kept_for": kept_for});
        core.add_node(id.into(), blob(&row));
    }
    core.add_node(
        "open".into(),
        blob(&json!({"type": "Doc", "_owner_id": "alice"})),
    );
    core.mark_dirty();
    let mut keys = BTreeSet::new();
    for (name, rows) in [
        ("alice/person", &["mine", "open", "other"][..]),
        ("alice/run", &["mine", "open"][..]),
        ("alice/unnamed", &["open"][..]),
    ] {
        let reader = authority(name, &["kg:read"]);
        let hidden = reader.hidden_rows(&core, "g");
        let seen: Vec<&str> = ["mine", "open", "other"]
            .into_iter()
            .filter(|id| !hidden.contains(*id))
            .collect();
        assert_eq!(seen, rows, "{name}");
        assert!(keys.insert(reader.view_cache_key()), "{name}");
    }
}
