//! MEDULLA-FEDERATED-QUERY-R740.5: the served graph write names its target graph with the
//! optional `graph` field, and `delete` clears it.
//!
//! The write event resolves in one function shared by every entry (`rdf_graph_write_event`):
//! the graph it targets, its mode and the update text the one coordinator commits. This file
//! proves that resolution; the committed effect through the running engine is proved by
//! `tests/federated/test_graph_media_types_served.py`.
#![cfg(feature = "sparql-http")]

use medulla_server_blob::sparql_http::{
    rdf_graph_write_event, validate_graph_name, RdfWriteMode, GRAPH_NAME_MAX_BYTES,
};

const REQUEST_GRAPH: &str = "request-graph";
const NT: &str = "<http://ex/a> <http://ex/p> \"v\" .\n";

fn envelope(extra: serde_json::Value) -> String {
    let mut object = serde_json::json!({
        "media_type": "application/n-triples", "mode": "replace", "body": NT,
    });
    for (key, value) in extra.as_object().expect("an object") {
        object[key] = value.clone();
    }
    object.to_string()
}

// spec: MEDULLA-FEDERATED-QUERY-R740.5
#[test]
fn graph_field_targets_one_graph_and_delete_clears_it() {
    // An absent or null `graph` writes the request graph, as before.
    for query in [
        envelope(serde_json::json!({})),
        envelope(serde_json::json!({"graph": null})),
    ] {
        let write = rdf_graph_write_event(&query, REQUEST_GRAPH).expect("resolves");
        assert_eq!(write.graph, REQUEST_GRAPH);
        assert_eq!(write.mode, RdfWriteMode::Replace);
        assert!(write.update.starts_with("CLEAR DEFAULT; INSERT DATA {"));
    }

    // A named graph is the target, kept byte for byte (`#` and percent-encoded bytes included).
    let name = "http://ex/g/one#frag%2Fment";
    let write = rdf_graph_write_event(&envelope(serde_json::json!({"graph": name})), REQUEST_GRAPH)
        .expect("resolves");
    assert_eq!(write.graph, name);
    assert!(write.update.contains("<http://ex/a>"), "{}", write.update);

    // `merge` keeps what the graph holds.
    let merge = rdf_graph_write_event(
        &envelope(serde_json::json!({"graph": name, "mode": "merge"})),
        REQUEST_GRAPH,
    )
    .expect("resolves");
    assert_eq!(merge.mode, RdfWriteMode::Merge);
    assert!(merge.update.starts_with("INSERT DATA {"));

    // `delete` needs neither a media type nor a body and clears the target.
    let delete = rdf_graph_write_event(
        &serde_json::json!({"mode": "delete", "graph": name}).to_string(),
        REQUEST_GRAPH,
    )
    .expect("resolves");
    assert_eq!(delete.mode, RdfWriteMode::Delete);
    assert_eq!(delete.graph, name);
    assert_eq!(delete.update, "CLEAR DEFAULT");

    // An empty, over-long or control-character name refuses before anything is planned.
    let too_long = "g".repeat(GRAPH_NAME_MAX_BYTES + 1);
    for bad in ["", too_long.as_str(), "line\nbreak"] {
        let refusal =
            rdf_graph_write_event(&envelope(serde_json::json!({"graph": bad})), REQUEST_GRAPH)
                .expect_err("a bad graph name refuses");
        assert_eq!(refusal.code(), "INVALID_ARGUMENT", "{bad:?}");
        assert!(validate_graph_name(bad).is_err());
    }
    let exact = "g".repeat(GRAPH_NAME_MAX_BYTES);
    assert!(validate_graph_name(&exact).is_ok());
    let not_text = rdf_graph_write_event(&envelope(serde_json::json!({"graph": 7})), REQUEST_GRAPH)
        .expect_err("a graph that is not text refuses");
    assert_eq!(not_text.code(), "RDF_PARSE_FAILED");
}
