//! Served acceptance of the connector surface projection
//! (MEDULLA-TYPED-PACKS-R102.2, R102.4, R102.6): the outbox consumer writes one
//! node per tool of the pack head into the pack graph, stamped with the
//! component id, entry revision, pack digest and lifecycle.

use std::sync::atomic::AtomicBool;

use medulla_catalog_types::connector_pack::{
    ConnectorPackIndex, PackAnnotations, PackEntryKind, PackImportResult,
};
use medulla_method_contract::contract::ResourceId;
use medulla_rdf::oxrdf::{NamedOrBlankNode, Term, Triple};

use medulla_handler_admin::connector_pack_projection::worker::sweep;
use medulla_handler_admin_test_harness::connector_pack_served::{
    bind, build_pack, head_of, import, imported, ok, tool, Content, Served, ADMIN, TENANT,
};

const CP: &str = "https://knuckles-team.github.io/ontology/connector-pack#";

type Pack = (ConnectorPackIndex, Vec<u8>);

/// The ontology of a pack whose `tools` all operate on one domain class.
fn surface_ontology(connector: &str, tools: &[&str]) -> Content {
    let mut body = String::from(
        "@prefix cp: <https://knuckles-team.github.io/ontology/connector-pack#> .\n\
         @prefix owl: <http://www.w3.org/2002/07/owl#> .\n\
         @prefix rdfs: <http://www.w3.org/2000/01/rdf-schema#> .\n\
         <https://example.org/Order> a owl:Class ;\n\
         rdfs:subClassOf <https://knuckles-team.github.io/ontology/core#Agreement> .\n",
    );
    for name in tools {
        body.push_str(&format!(
            "<tool://{connector}/{name}> cp:operatesOn <https://example.org/Order> .\n"
        ));
    }
    Content {
        kind: PackEntryKind::Ontology,
        uri: format!("ontology://{connector}/surface.ttl"),
        name: "surface.ttl".to_string(),
        media_type: "text/turtle",
        body: body.into_bytes(),
        input_schema: None,
        annotations: PackAnnotations::default(),
        references: Vec::new(),
    }
}

fn pack(connector: &str, tools: &[&str]) -> Pack {
    let mut entries: Vec<Content> = tools
        .iter()
        .map(|name| tool(connector, name, "A tool."))
        .collect();
    entries.push(surface_ontology(connector, tools));
    build_pack(connector, &entries)
}

/// Run the projection worker until the outbox is drained.
async fn project(served: &Served) {
    let subscribed = AtomicBool::new(false);
    while sweep(&served.state, &subscribed).await.unwrap() {}
}

/// Every triple of the connector's pack graph; empty before it exists.
async fn pack_triples(served: &Served, connector: &str) -> Vec<Triple> {
    let graph = medulla_catalog_types::connector_pack::ids::pack_projection_graph_name(
        TENANT,
        &ResourceId::new(connector).unwrap(),
    )
    .unwrap();
    let state = served.state.read().await;
    match state.registry.get(&graph) {
        Some(entry) => medulla_rdf::mapping::export_triples(&entry.core, &graph).unwrap(),
        None => Vec::new(),
    }
}

/// The values of `predicate` on the node `subject`, sorted.
fn values(triples: &[Triple], subject: &str, predicate: &str) -> Vec<String> {
    let mut found: Vec<String> = triples
        .iter()
        .filter(|triple| {
            matches!(&triple.subject, NamedOrBlankNode::NamedNode(node) if node.as_str() == subject)
                && triple.predicate.as_str() == predicate
        })
        .map(|triple| match &triple.object {
            Term::Literal(literal) => literal.value().to_string(),
            Term::NamedNode(node) => node.as_str().to_string(),
            other => other.to_string(),
        })
        .collect();
    found.sort();
    found
}

fn cp(local: &str) -> String {
    format!("{CP}{local}")
}

fn tool_node(connector: &str, name: &str) -> String {
    format!("tool://{connector}/{name}")
}

// spec: MEDULLA-TYPED-PACKS-R102.2
#[tokio::test]
async fn surface_nodes_follow_pack_head() {
    let connector = "r102-follow";
    let served = Served::new();
    let _env = served.with_graph_persistence().await;
    bind(&served, connector, ADMIN).await;
    let first = imported(&served, &pack(connector, &["a", "b"]), None).await;
    project(&served).await;
    let triples = pack_triples(&served, connector).await;
    for name in ["a", "b"] {
        let node = tool_node(connector, name);
        assert_eq!(values(&triples, &node, &cp("lifecycle")), ["active"]);
        assert_eq!(
            values(&triples, &node, &cp("componentId")),
            [format!("mcp:{connector}/tool/{name}")]
        );
        assert_eq!(
            values(&triples, &node, &cp("operatesOn")),
            ["https://example.org/Order"]
        );
    }

    // The next head withdraws tool b: its node stays, marked withdrawn, with
    // exactly one lifecycle value (the old one is replaced, not merged).
    let second = imported(&served, &pack(connector, &["a"]), Some(head_of(&first))).await;
    project(&served).await;
    let triples = pack_triples(&served, connector).await;
    let withdrawn = tool_node(connector, "b");
    assert_eq!(
        values(&triples, &withdrawn, &cp("lifecycle")),
        ["withdrawn"]
    );
    assert!(values(&triples, &withdrawn, &cp("operatesOn")).is_empty());
    assert_eq!(
        values(&triples, &tool_node(connector, "a"), &cp("lifecycle")),
        ["active"]
    );

    // A later import restores it.
    imported(
        &served,
        &pack(connector, &["a", "b"]),
        Some(head_of(&second)),
    )
    .await;
    project(&served).await;
    let triples = pack_triples(&served, connector).await;
    assert_eq!(values(&triples, &withdrawn, &cp("lifecycle")), ["active"]);
}

// spec: MEDULLA-TYPED-PACKS-R102.4
#[tokio::test]
async fn outbox_consumer_writes_surface_nodes() {
    let connector = "r102-outbox";
    let served = Served::new();
    let _env = served.with_graph_persistence().await;
    bind(&served, connector, ADMIN).await;
    imported(&served, &pack(connector, &["a"]), None).await;
    let node = tool_node(connector, "a");
    assert!(
        values(
            &pack_triples(&served, connector).await,
            &node,
            &cp("componentId")
        )
        .is_empty(),
        "nothing is projected before the consumer runs"
    );
    let subscribed = AtomicBool::new(false);
    assert!(sweep(&served.state, &subscribed).await.unwrap());
    let written = pack_triples(&served, connector).await;
    assert_eq!(values(&written, &node, &cp("componentId")).len(), 1);
    assert!(!sweep(&served.state, &subscribed).await.unwrap());
    assert_eq!(
        pack_triples(&served, connector).await.len(),
        written.len(),
        "a second sweep writes nothing"
    );
}

// spec: MEDULLA-TYPED-PACKS-R102.6
#[tokio::test]
async fn surface_nodes_carry_pack_digest() {
    let connector = "r102-digest";
    let served = Served::new();
    let _env = served.with_graph_persistence().await;
    bind(&served, connector, ADMIN).await;
    let receipt = imported(&served, &pack(connector, &["a", "b"]), None).await;
    project(&served).await;
    let triples = pack_triples(&served, connector).await;
    let digest = receipt.pack_digest.to_hex();
    assert_eq!(digest.len(), 64);
    assert!(digest
        .bytes()
        .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)));
    for name in ["a", "b"] {
        let node = tool_node(connector, name);
        assert_eq!(
            values(&triples, &node, &cp("packDigest")),
            std::slice::from_ref(&digest)
        );
        let revision = values(&triples, &node, &cp("entryRevision"));
        assert_eq!(revision.len(), 1, "{name}");
        assert!(revision[0].parse::<u64>().unwrap() >= 1, "{name}");
    }
}

/// [`pack`] with one tool `a` and more statements in its ontology.
fn pack_stating(connector: &str, statements: &str) -> Pack {
    let mut ontology = surface_ontology(connector, &["a"]);
    ontology.body.extend_from_slice(statements.as_bytes());
    build_pack(connector, &[tool(connector, "a", "A tool."), ontology])
}

/// The warnings of the pack status a client of the previous release reads.
async fn plain_warnings(served: &Served, connector: &str) -> Vec<(String, String)> {
    use medulla_catalog_types::connector_pack::{ConnectorPackOp, ConnectorPackStatusRequest};
    let request = ConnectorPackStatusRequest {
        tenant_id: TENANT.to_string(),
        connector: ResourceId::new(connector).unwrap(),
        full: false,
    };
    let response = served
        .pack("plain-status", ConnectorPackOp::Status { request })
        .await;
    let status: serde_json::Value =
        medulla_handler_admin_test_harness::connector_pack_served::ok("plain status", response);
    let warnings = status["warnings"].as_array().expect("warnings");
    let text = |value: &serde_json::Value| value.as_str().unwrap().to_string();
    warnings
        .iter()
        .map(|row| (text(&row["code"]), text(&row["detail"])))
        .collect()
}

// spec: MEDULLA-TYPED-PACKS-R105.10.6
/// A pack whose class extends only a class that a release renamed is imported, and its graph
/// holds the current class.
#[tokio::test]
async fn a_class_under_a_retired_core_class_extends_the_current_one() {
    let connector = "r105-retired";
    let retired = medulla_types::ontology_iri!("infrastructure#Host");
    let served = Served::new();
    let _env = served.with_graph_persistence().await;
    bind(&served, connector, ADMIN).await;
    let class = format!(
        "@prefix infra: <{}> .\n<https://example.org/Node> a owl:Class ;\n\
         rdfs:subClassOf infra:Host .\n",
        medulla_types::ontology_iri!("infrastructure#")
    );
    imported(&served, &pack_stating(connector, &class), None).await;
    project(&served).await;
    let triples = pack_triples(&served, connector).await;
    assert_eq!(
        values(
            &triples,
            "https://example.org/Node",
            "http://www.w3.org/2000/01/rdf-schema#subClassOf"
        ),
        [medulla_types::ontology_iri!("core#Machine")]
    );
    assert!(!triples
        .iter()
        .any(|triple| triple.to_string().contains(&format!("<{retired}>"))));
    let warnings = plain_warnings(&served, connector).await;
    assert!(
        warnings.iter().any(|(_, detail)| detail.contains(retired)),
        "the status names the old term: {warnings:?}"
    );
}

// spec: MEDULLA-TYPED-PACKS-R105.10.6
/// No address of a retired namespace reaches the graph of a pack: one with a current form is read
/// as that, and one without is refused by its name.
#[tokio::test]
async fn an_address_of_a_retired_namespace_never_reaches_the_graph() {
    let served = Served::new();
    let _env = served.with_graph_persistence().await;
    let connector = "r105-moved";
    bind(&served, connector, ADMIN).await;
    let class = "@prefix kg: <http://knuckles.team/kg#> .\n\
         @prefix app: <http://knuckles.team/kg/moved#> .\n\
         app:Scene a owl:Class ; rdfs:subClassOf kg:Agreement .\n";
    imported(&served, &pack_stating(connector, class), None).await;
    project(&served).await;
    let triples = pack_triples(&served, connector).await;
    assert_eq!(
        values(
            &triples,
            medulla_types::ontology_iri!("moved#Scene"),
            "http://www.w3.org/2000/01/rdf-schema#subClassOf"
        ),
        [medulla_types::ontology_iri!("core#Agreement")]
    );
    assert!(!triples
        .iter()
        .any(|triple| triple.to_string().contains("knuckles.team/")));

    let unknown = "http://knuckles.team/nowhere#Scene";
    let connector = "r105-unknown";
    bind(&served, connector, ADMIN).await;
    let class = format!("<{unknown}> a owl:Class ; rdfs:subClassOf <https://example.org/A> .\n");
    let answer = ok(
        "Import",
        import(&served, &pack_stating(connector, &class), None).await,
    );
    let PackImportResult::Rejected { violations, .. } = answer else {
        panic!("the pack must be refused: {answer:?}");
    };
    assert!(
        violations
            .iter()
            .any(|found| found.detail.contains(unknown)),
        "{violations:?}"
    );
}

// spec: MEDULLA-TYPED-PACKS-R002.8
#[tokio::test]
async fn a_stale_event_projects_the_current_head_and_commits_nothing() {
    let connector = "r002-8-stale";
    let served = Served::new();
    let _env = served.with_graph_persistence().await;
    bind(&served, connector, ADMIN).await;
    let first = imported(&served, &pack(connector, &["a", "b"]), None).await;
    imported(&served, &pack(connector, &["a"]), Some(head_of(&first))).await;
    project(&served).await;
    let before = pack_triples(&served, connector).await;
    let withdrawn = tool_node(connector, "b");
    assert_eq!(values(&before, &withdrawn, &cp("lifecycle")), ["withdrawn"]);

    // The first import's event arrives after the head is already visible:
    // `project` answers the current head, finds it visible and commits nothing.
    let store = medulla_persistence_records::agent_library::shared_agent_library(&served.state)
        .await
        .unwrap();
    let projected = medulla_handler_admin::connector_pack_projection::worker::test_access::project(
        &served.state,
        &store,
        TENANT,
        &ResourceId::new(connector).unwrap(),
    )
    .await
    .unwrap();
    assert!(!projected, "a visible head is not projected again");
    let after = pack_triples(&served, connector).await;
    assert_eq!(after.len(), before.len());
    assert_eq!(values(&after, &withdrawn, &cp("lifecycle")), ["withdrawn"]);
    assert_eq!(
        values(&after, &tool_node(connector, "a"), &cp("lifecycle")),
        ["active"]
    );
}
