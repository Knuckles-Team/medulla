//! A text piece is read only by who reads the current version of its document in full.

use std::collections::BTreeSet;

use medulla_graph_core::graph::GraphCore;
use medulla_graph_core::row_markings::*;
use serde_json::{json, Value};

fn blob(row: Value) -> Vec<u8> {
    rmp_serde::to_vec_named(&row).unwrap()
}

fn piece(of: Value, version: Value) -> Value {
    json!({
        "type": "KnowledgeAtom", "chunk": {"ordinal": 0}, "text": "secret",
        (PIECE_OF_KEY): of, (PIECE_VERSION_KEY): version,
    })
}

// spec: MEDULLA-IDENTITY-R944
#[test]
fn a_piece_follows_the_current_version_of_its_document() {
    let core = GraphCore::new();
    let document = |marked: bool| {
        let markings = if marked { json!(["pii"]) } else { json!([]) };
        json!({"type": "Document", (TEXT_VERSION_KEY): "v2", "source_access_markings": markings})
    };
    let mut fact = piece(json!("open"), json!("v1"));
    fact.as_object_mut().unwrap().remove("chunk");
    for (id, row) in [
        ("open", document(false)),
        ("marked", document(true)),
        ("current", piece(json!("open"), json!("v2"))),
        ("earlier", piece(json!("open"), json!("v1"))),
        ("of-marked", piece(json!("marked"), json!("v2"))),
        ("gone", piece(json!("nowhere"), json!("v2"))),
        ("unlinked", piece(json!(null), json!(null))),
        ("of-a-piece", piece(json!("current"), json!("v2"))),
        ("fact", fact),
    ] {
        core.add_node(id.into(), blob(row));
    }
    core.add_edge("earlier".into(), "open".into(), blob(json!({"n": 1})))
        .unwrap();
    for (id, marked) in [
        ("open", false),
        ("marked", true),
        ("current", false),
        ("of-marked", true),
        ("unlinked", true),
        ("fact", false),
        ("absent", false),
    ] {
        assert_eq!(is_marked(&core, id), marked, "{id}");
    }
    let shown = |held: &[&str]| {
        let held: BTreeSet<String> = held.iter().map(|name| name.to_string()).collect();
        let mut view = core.analysis_snapshot();
        withhold_marked_rows(&mut view, &held);
        assert!(view.edge_properties.is_empty());
        let shown: BTreeSet<String> = view.node_properties.keys().cloned().collect();
        shown
    };
    let ids = |ids: &[&str]| -> BTreeSet<String> { ids.iter().map(|id| id.to_string()).collect() };
    assert_eq!(shown(&[]), ids(&["current", "fact", "marked", "open"]));
    assert_eq!(
        shown(&["pii"]),
        ids(&["current", "fact", "marked", "of-marked", "open"])
    );
}

// spec: MEDULLA-IDENTITY-R944
#[test]
fn a_piece_without_its_document_at_hand_is_withheld() {
    let held = BTreeSet::new();
    let row = piece(json!("open"), json!("v1"));
    let withheld = withheld_by_markings(&blob(row.clone()), &held).unwrap();
    assert_eq!(withheld, Withheld::Document);
    let notice: Value = rmp_serde::from_slice(&withheld.notice()).unwrap();
    assert_eq!(notice, json!({"_redacted": true}));
    let mut owned = row;
    owned["_owner_id"] = json!("usr:a");
    assert_eq!(withheld_by_markings(&blob(owned), &held), None);
}
