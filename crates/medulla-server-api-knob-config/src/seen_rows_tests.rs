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

/// A row that the graph names and whose content does not come is hidden for every rule that says
/// who may read it. A row the graph does not have stays an absent one.
// spec: MEDULLA-IDENTITY-R944
#[test]
fn a_row_without_its_content_is_hidden_and_an_absent_one_is_absent() {
    let core = Arc::new(GraphCore::new());
    let marked = json!({"type": "Doc", "_markings": ["pii"]});
    core.add_node("doc".into(), blob(&marked));
    core.image().node_properties.remove("doc");
    assert!(core.has_node("doc"));

    for (agent, engine) in [("alice", false), ("etl", true)] {
        let reader = authority(agent, &["kg:read"]);
        assert!(!reader.row_exists(&core, "doc"), "{agent}");
        assert!(!reader.row_readable(&core, "doc"), "{agent}");
        assert!(reader.lacks_a_marking_of(&core), "{agent}");
        let seen = SeenRows::of(Some(&reader), &core, "g").unwrap();
        assert!(!seen.sees("doc"), "{agent}");
        assert!(seen.sees("nowhere"), "{agent}");
        assert!(!reader.row_exists(&core, "nowhere"), "{agent}");
        assert_eq!(seen.engine, engine);
    }
    // No embedding of it goes into the copy of a reader.
    assert!(crate::row_sight::lacks_marking(
        &core,
        "doc",
        &BTreeSet::new()
    ));
}

/// Somebody who may not read a row never finds it while the graph takes over a new image of its
/// rows, and it does not count as one without markings.
// spec: MEDULLA-IDENTITY-R944
#[test]
fn a_hidden_row_stays_hidden_while_the_graph_takes_over_its_rows() {
    use std::sync::atomic::{AtomicBool, Ordering};
    let core = Arc::new(GraphCore::new());
    let private = json!({"type": "Doc", "_owner_id": "bob", "_shared_scope": "private"});
    for at in 0..4_000 {
        core.add_node(format!("doc{at}"), blob(&private));
    }
    let done = AtomicBool::new(false);
    std::thread::scope(|scope| {
        scope.spawn(|| {
            for _ in 0..60 {
                core.replace_snapshot(core.snapshot()).unwrap();
            }
            done.store(true, Ordering::Release);
        });
        for start in 0..3 {
            let (core, done) = (&core, &done);
            scope.spawn(move || {
                let reader = authority("alice", &["kg:read"]);
                let mut at = start;
                while !done.load(Ordering::Acquire) {
                    at = (at + 7) % 4_000;
                    let id = format!("doc{at}");
                    assert!(!reader.row_exists(core, &id), "{id} is found");
                    let seen = SeenRows::of(Some(&reader), core, "g").unwrap();
                    assert!(!seen.sees(&id), "{id} is seen");
                }
            });
        }
    });
}

/// A request that reads while the graph takes over other rows goes on with the rows it began
/// with, and sees none that the rights of now keep from it. Alone and in the whole graph it sees
/// the same rows, and the next request sees what the new rows say.
// spec: MEDULLA-DURABLE-KERNEL-R064.10
#[test]
fn a_request_over_an_older_image_sees_no_row_the_rights_of_now_hide() {
    use medulla_semantic_index::unreadable::Watched;
    let (mut kept, mut lost) = (0, 0);
    for seed in 0..120 {
        let core = random_graph(seed);
        core.serve();
        let next = random_graph(seed + 1_000);
        let was = GraphCore::from_snapshot(core.snapshot(), 1).unwrap();
        let ids: BTreeSet<String> = core.node_ids().into_iter().collect();
        let all: BTreeSet<String> = ids.iter().cloned().chain(next.node_ids()).collect();
        for (agent, scopes) in [
            ("alice", &["kg:read"][..]),
            ("bob", &["kg:read", "marking:pii", "marking:gold"][..]),
            ("alice/person", &["kg:read"][..]),
        ] {
            core.replace_snapshot(was.snapshot()).unwrap();
            let before = authority(agent, scopes).hidden_rows(&core, "g");
            let after = authority(agent, scopes).hidden_rows(&next, "g");
            let request = async {
                core.replace_snapshot(next.snapshot()).unwrap();
                let whole = authority(agent, scopes).hidden_rows(&core, "g");
                let reader = authority(agent, scopes);
                let seen = SeenRows::of(Some(&reader), &core, "g").unwrap();
                for id in &ids {
                    let sees = seen.sees(id);
                    assert_eq!(sees, !whole.contains(id), "seed {seed}, {agent}: {id}");
                    if sees {
                        assert!(
                            !before.contains(id),
                            "seed {seed}, {agent}: {id} was hidden"
                        );
                        assert!(!after.contains(id), "seed {seed}, {agent}: {id} is hidden");
                        assert_eq!(seen.node_properties(id), was.get_node_properties(id));
                        kept += 1;
                    } else if !before.contains(id) {
                        lost += 1;
                    }
                }
                let view = reader.cached_filter_view(&core);
                for id in &ids {
                    if view.node_map.contains_key(id) {
                        let hidden = !reader.row_exists(&core, id);
                        assert!(!hidden, "seed {seed}, {agent}: {id} is in the view");
                    }
                }
            };
            let (refused, mut request) =
                (false, std::pin::pin!(Watched::new(request).on_reading()));
            let waker = std::task::Waker::noop();
            let polled = std::future::Future::poll(
                request.as_mut(),
                &mut std::task::Context::from_waker(waker),
            );
            assert_eq!(polled, std::task::Poll::Ready(((), refused)));
            let reader = authority(agent, scopes);
            let seen = SeenRows::of(Some(&reader), &core, "g").unwrap();
            for id in &all {
                assert_eq!(
                    seen.sees(id),
                    !after.contains(id),
                    "seed {seed}: {id} afterwards"
                );
            }
        }
    }
    assert!(kept > 500 && lost > 200, "{kept} kept, {lost} lost");
}
