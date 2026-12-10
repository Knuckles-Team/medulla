use medulla_graph_core::graph::*;

fn props(value: serde_json::Value) -> Vec<u8> {
    rmp_serde::to_vec_named(&value).unwrap()
}

// spec: MEDULLA-REPO-INGEST-R009.1
#[test]
fn typed_edges_are_addressable_by_relation_type_triple() {
    let core = GraphCore::new();
    core.add_node("a".into(), props(serde_json::json!({"type": "Function"})));
    core.add_node("b".into(), props(serde_json::json!({"type": "Function"})));

    core.add_typed_edge(
        "a".into(),
        "b".into(),
        "declares".into(),
        props(serde_json::json!({})),
    )
    .unwrap();
    core.add_typed_edge(
        "a".into(),
        "b".into(),
        "calls".into(),
        props(serde_json::json!({})),
    )
    .unwrap();
    core.add_typed_edge(
        "a".into(),
        "b".into(),
        "testedBy".into(),
        props(serde_json::json!({})),
    )
    .unwrap();

    // All three relation types between the same pair are retrievable by type.
    let mut types: Vec<String> = core
        .typed_edges_between("a", "b")
        .into_iter()
        .map(|(rel, _)| rel)
        .collect();
    types.sort();
    assert_eq!(types, vec!["calls", "declares", "testedBy"]);

    // Re-adding one of the three triples is idempotent: it overwrites the
    // existing typed edge's properties in place rather than accumulating a
    // duplicate parallel edge under the same (source, target, relation_type).
    core.add_typed_edge(
        "a".into(),
        "b".into(),
        "declares".into(),
        props(serde_json::json!({"note": "re-added"})),
    )
    .unwrap();
    let after_readd = core.typed_edges_between("a", "b");
    assert_eq!(
        after_readd.len(),
        3,
        "re-adding an existing triple must not duplicate it"
    );
    let declares_blob = after_readd
        .iter()
        .find(|(rel, _)| rel == "declares")
        .map(|(_, blob)| blob.clone())
        .expect("declares edge still present after re-add");
    let declares_val = medulla_types::msgpack::decode_property_value(&declares_blob).unwrap();
    assert_eq!(
        declares_val.get("note").and_then(|v| v.as_str()),
        Some("re-added"),
        "re-add must overwrite the stored properties"
    );

    // Removing one type leaves the other two untouched.
    core.remove_typed_edge("a".into(), "b".into(), "calls".into());
    let mut remaining: Vec<String> = core
        .typed_edges_between("a", "b")
        .into_iter()
        .map(|(rel, _)| rel)
        .collect();
    remaining.sort();
    assert_eq!(remaining, vec!["declares", "testedBy"]);
}
