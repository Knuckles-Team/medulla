//! `:MemoryShape` and the check of `MemoryRemember` state one rule
//! (MEDULLA-DECISION-ENGINE-R651.13, R651.14): what the one refuses, the other does not admit.

use super::memory_surface_tests::record;
use medulla_graph_core::graph::GraphCore;
use medulla_graph_schema_sources::GraphSchemaSources;
use medulla_h_graph_gateway::graph_ops::memory_surface::{
    admit_remember, node_id, tenant_max_bytes, Admitted, Author, Rememberer,
};
use medulla_protocol_types::protocol::Method;
use medulla_work_types::memory::{
    MemoryAuthor, MemoryAuthorKind, MemoryLink, MemoryRelation, MemoryRememberRequest, MemoryTier,
};

const KG: &str = "https://knuckles-team.github.io/ontology/core#";
const TENANT: &str = "tenant-a";

fn by(kind: MemoryAuthorKind) -> Author {
    let agent = kind == MemoryAuthorKind::Agent;
    Author {
        author: MemoryAuthor {
            kind,
            agent: agent.then(|| "agent:notes".to_string()),
            run_id: agent.then(|| "run-1".to_string()),
            stated: false,
        },
        agent_node: None,
    }
}

fn request(id: &str, links: &[(MemoryRelation, &str)]) -> MemoryRememberRequest {
    MemoryRememberRequest {
        links: links
            .iter()
            .map(|(relation, target)| MemoryLink {
                relation: *relation,
                target: target.to_string(),
            })
            .collect(),
        ..MemoryRememberRequest::new(
            record(TENANT, id, MemoryTier::Semantic, "tea at four"),
            Vec::new(),
        )
    }
}

fn admit(
    core: &GraphCore,
    owner: &str,
    author: Author,
    request: &MemoryRememberRequest,
) -> Result<Admitted, String> {
    let who = Rememberer {
        owner: Some(owner),
        author: Some(author),
        ..Rememberer::engine(TENANT)
    };
    admit_remember(core, &who, request, &Default::default(), tenant_max_bytes())
}

/// The triples of one memory as the ontology names its keys and links.
fn triples(owner: &str, author: &MemoryAuthor, request: &MemoryRememberRequest) -> String {
    let id = node_id(TENANT, request.record.memory_id.as_str());
    let mut lines = vec![
        // The check at commit reads the types that follow, too (MEDULLA-UNIFIED-DATA-PLANE-R796).
        "a :SemanticMemory, :Memory".to_string(),
        format!(":memoryOwner \"{owner}\""),
        format!(":memoryTenant \"{TENANT}\""),
        format!(":memoryTime {}", request.record.timestamp_ms),
        format!(":memoryAuthorKind \"{}\"", author.kind.stored()),
    ];
    if let Some(agent) = &author.agent {
        lines.push(format!(":memoryAuthorAgent \"{agent}\""));
    }
    if let Some(run) = &author.run_id {
        lines.push(format!(":memoryAuthorRun \"{run}\""));
    }
    for link in &request.links {
        lines.push(format!(
            ":{} <urn:{}>",
            link.relation.relationship(),
            link.target
        ));
    }
    format!("<urn:{id}> {} .\n", lines.join(" ;\n    "))
}

// spec: MEDULLA-DECISION-ENGINE-R651.13, MEDULLA-DECISION-ENGINE-R651.14
#[test]
fn the_check_and_the_shape_agree() {
    use MemoryAuthorKind::{Agent, Person};
    use MemoryRelation::*;
    let sources = GraphSchemaSources::default();
    let foundation = sources.core.get("core:foundation-shapes@1").unwrap();
    let shapes = foundation.shapes_ttl.clone().unwrap().to_string();

    let core = GraphCore::new();
    let thing = rmp_serde::to_vec_named(&serde_json::json!({"type": "Service"})).unwrap();
    for id in ["thing-1", "thing-2"] {
        core.add_node(id.to_string(), thing.clone());
    }
    let mut data = format!(
        "@prefix : <{KG}> .\n\
         <urn:thing-1> a :Service .\n<urn:thing-2> a :Service .\n"
    );
    for (owner, id) in [("ada", "own"), ("bob", "foreign")] {
        let stored = request(id, &[]);
        let Admitted::Write(write, ..) = admit(&core, owner, by(Person), &stored).unwrap() else {
            panic!("a first remember writes");
        };
        let Method::BatchUpdate { operations_msgpack } = *write else {
            panic!("an admitted write is one batch");
        };
        medulla_graph_algos::algorithms::batch_update(&core, &operations_msgpack).unwrap();
        data.push_str(&triples(owner, &by(Person).author, &stored));
    }
    let (own, foreign) = (node_id(TENANT, "own"), node_id(TENANT, "foreign"));

    let mut cases: Vec<(MemoryAuthorKind, Vec<(MemoryRelation, &str)>)> = vec![
        (Person, vec![]),
        (Agent, vec![]),
        (Person, vec![(About, "thing-1"), (About, "thing-2")]),
        (
            Agent,
            vec![(RememberedFor, "thing-1"), (RememberedFor, "thing-2")],
        ),
        (Agent, vec![(AskedBy, "thing-1"), (AskedBy, "thing-2")]),
    ];
    for author in [Person, Agent] {
        for relation in [About, DerivedFrom, RememberedFor, LedTo, AskedBy] {
            cases.push((author, vec![(relation, "thing-1")]));
        }
    }
    for relation in [Replaces, Supports, Contradicts] {
        for target in ["thing-1", own.as_str(), foreign.as_str()] {
            cases.push((Person, vec![(relation, target)]));
        }
    }
    let mut refused = 0;
    for (author, links) in cases {
        let new = request("new", &links);
        let admitted = admit(&core, "ada", by(author), &new);
        let whole = format!("{data}{}", triples("ada", &by(author).author, &new));
        let report = medulla_shacl::validate_turtle(&shapes, &whole).expect("validation runs");
        assert_eq!(
            admitted.is_ok(),
            report.conforms,
            "{author:?} {links:?}: {:?} {report:?}",
            admitted.err()
        );
        refused += usize::from(!report.conforms);
    }
    // Two agents, two questions, a question to a person, and three links each to a thing and to
    // the memory of somebody else.
    assert_eq!(refused, 9);
}
