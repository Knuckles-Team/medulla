use medulla_protocol_types::protocol::Method;

// spec: MEDULLA-FEDERATED-QUERY-R746.1
#[test]
fn sparql_dataset_fields_default_empty_and_round_trip() {
    let old: Method = serde_json::from_str(
        r#"{"method":"Sparql","params":{"query":"SELECT * WHERE { ?s ?p ?o }"}}"#,
    )
    .expect("a request without the dataset fields still decodes");
    let Method::Sparql {
        default_graph_uris,
        named_graph_uris,
        ..
    } = &old
    else {
        panic!("decoded a different method");
    };
    assert!(default_graph_uris.is_empty());
    assert!(named_graph_uris.is_empty());
    let encoded = serde_json::to_string(&old).expect("encodes");
    assert!(!encoded.contains("default_graph_uris"), "{encoded}");
    assert!(!encoded.contains("named_graph_uris"), "{encoded}");

    let named: Method = serde_json::from_str(
        r#"{"method":"Sparql","params":{"query":"ASK {}","default_graph_uris":["http://ex/a#frag%2F"],"named_graph_uris":["http://ex/b"]}}"#,
    )
    .expect("a request with the dataset fields decodes");
    let again: Method =
        serde_json::from_str(&serde_json::to_string(&named).expect("encodes")).expect("decodes");
    let Method::Sparql {
        default_graph_uris,
        named_graph_uris,
        ..
    } = again
    else {
        panic!("decoded a different method");
    };
    assert_eq!(default_graph_uris, vec!["http://ex/a#frag%2F".to_string()]);
    assert_eq!(named_graph_uris, vec!["http://ex/b".to_string()]);
}
