//! MEDULLA-UNIFIED-DATA-PLANE-R793: integrity constraints evaluate the post-state of the
//! graph management operations `ADD`, `COPY`, `MOVE` and `CLEAR`.
//!
//! `execute` replays the whole update on a shadow store, diffs every graph against its base
//! and asks the write guard before it commits. These cases drive the four operations, each
//! with and without `SILENT`, through that path against an enforcing policy and assert the
//! verdict follows the post-state and that a refusal leaves every graph of the request
//! unchanged, the source of a `MOVE` included.
#![cfg(feature = "sparql")]

use medulla_rdf::sparql::{execute, Dataset, Projection, QueryOutcome};
use medulla_rdf_update::update::{
    engine::{execute_str, UpdateError},
    store::MapStore,
};
use medulla_shacl::{IcvPolicy, IcvPolicyRegistry};

const PREFIXES: &str = r#"
@prefix sh:   <http://www.w3.org/ns/shacl#> .
@prefix rdf:  <http://www.w3.org/1999/02/22-rdf-syntax-ns#> .
@prefix ex:   <http://example.org/> .
"#;

const SRC: &str = "http://example.org/src";
const DST: &str = "http://example.org/dst";

/// A person has at most one manager.
const AT_MOST_ONE_MANAGER: &str = r#"
ex:PersonShape a sh:NodeShape ;
    sh:targetClass ex:Person ;
    sh:property [ sh:path ex:manager ; sh:maxCount 1 ] .
"#;

/// The node `ex:a` has at least one department, whether or not the graph describes it.
const NEEDS_A_DEPARTMENT: &str = r#"
ex:KeyShape a sh:NodeShape ;
    sh:targetNode ex:a ;
    sh:property [ sh:path ex:dept ; sh:minCount 1 ] .
"#;

fn policy(shapes: &str) -> IcvPolicy {
    IcvPolicy::from_turtle(&format!("{PREFIXES}{shapes}")).expect("shapes parse")
}

/// A registry that enforces `source_shapes` on the source graph and `target_shapes` on the
/// target graph; the default graph carries no constraint.
fn registry(source_shapes: &str, target_shapes: &str) -> IcvPolicyRegistry {
    IcvPolicyRegistry::new()
        .with(None, policy(""))
        .with(Some(SRC), policy(source_shapes))
        .with(Some(DST), policy(target_shapes))
}

/// Run one update against the store under a registry.
fn run(store: &MapStore, update: &str, registry: &IcvPolicyRegistry) -> Result<(), UpdateError> {
    execute_str(update, store, &Projection::raw(), registry).map(|_| ())
}

/// Seed both graphs under a registry that constrains nothing, so a base may start in any state.
fn seed(source_data: &str, target_data: &str) -> MapStore {
    let store = MapStore::new();
    let open = registry("", "");
    let insert = |graph: &str, data: &str| {
        run(
            &store,
            &format!(
                "PREFIX ex: <http://example.org/> INSERT DATA {{ GRAPH <{graph}> {{ {data} }} }}"
            ),
            &open,
        )
        .expect("seed");
    };
    insert(SRC, source_data);
    insert(DST, target_data);
    store
}

/// The triples of one graph as sorted `s p o` lines.
fn contents(store: &MapStore, graph: &str) -> Vec<String> {
    let view = store.core_of(Some(graph)).analysis_snapshot();
    match execute(
        &Dataset::new(&view, Vec::new()),
        "SELECT ?s ?p ?o WHERE { ?s ?p ?o }",
        &Projection::raw(),
        None,
    )
    .expect("select")
    {
        QueryOutcome::Solutions(result) => {
            // A solution row is an unordered map, so its debug text varies from run to run;
            // the table's text rows follow the projected variables.
            let mut lines: Vec<String> = result
                .to_text_rows()
                .1
                .iter()
                .map(|row| format!("{row:?}"))
                .collect();
            lines.sort();
            lines
        }
        _ => panic!("expected solutions"),
    }
}

const TWO_MANAGERS: &str = "ex:a a ex:Person ; ex:manager ex:m1 , ex:m2 .";
const ONE_MANAGER: &str = "ex:b a ex:Person ; ex:manager ex:m3 .";
const HAS_DEPARTMENT: &str = "ex:a ex:dept ex:d1 .";

fn operations(silent: &str) -> [(&'static str, String); 3] {
    [
        ("ADD", format!("ADD {silent} <{SRC}> TO <{DST}>")),
        ("COPY", format!("COPY {silent} <{SRC}> TO <{DST}>")),
        ("MOVE", format!("MOVE {silent} <{SRC}> TO <{DST}>")),
    ]
}

/// Run one refusing case and assert that the guard names the graph and that nothing moved.
fn assert_refused_and_unchanged(
    store: &MapStore,
    update: &str,
    registry: &IcvPolicyRegistry,
    refused_graph: &str,
    label: &str,
) {
    let before = (contents(store, SRC), contents(store, DST));
    match run(store, update, registry).expect_err(label) {
        UpdateError::Rejected(rejection) => {
            assert_eq!(rejection.graph.as_deref(), Some(refused_graph), "{label}");
            let details = rejection.details.to_string();
            assert!(
                details.contains("witness"),
                "{label}: the violation is introduced and named"
            );
        }
        other => panic!("{label}: expected a guard refusal, got {other:?}"),
    }
    let after = (contents(store, SRC), contents(store, DST));
    assert_eq!(before, after, "{label}: a refusal changes no graph");
}

// spec: MEDULLA-UNIFIED-DATA-PLANE-R793
#[test]
fn add_copy_move_and_clear_are_guarded_on_their_post_state() {
    for silent in ["", "SILENT"] {
        // ADD, COPY and MOVE whose resulting target graph violates a shape refuse, SILENT or not.
        for (name, update) in operations(silent) {
            let store = seed(TWO_MANAGERS, ONE_MANAGER);
            assert_refused_and_unchanged(
                &store,
                &update,
                &registry("", AT_MOST_ONE_MANAGER),
                DST,
                &format!("{name} {silent} into a violating target"),
            );
            assert!(
                contents(&store, SRC).len() >= 3,
                "{name}: the source keeps its triples"
            );
        }

        // A MOVE and a CLEAR that remove triples a shape requires refuse; the source of the
        // MOVE is unchanged.
        let store = seed(HAS_DEPARTMENT, ONE_MANAGER);
        assert_refused_and_unchanged(
            &store,
            &format!("MOVE {silent} <{SRC}> TO <{DST}>"),
            &registry(NEEDS_A_DEPARTMENT, ""),
            SRC,
            &format!("MOVE {silent} that removes a required triple"),
        );
        let store = seed(HAS_DEPARTMENT, ONE_MANAGER);
        assert_refused_and_unchanged(
            &store,
            &format!("CLEAR {silent} GRAPH <{SRC}>"),
            &registry(NEEDS_A_DEPARTMENT, ""),
            SRC,
            &format!("CLEAR {silent} that removes a required triple"),
        );

        // The same operations accept when the post-state conforms.
        for (name, update) in operations(silent) {
            let store = seed(ONE_MANAGER, "ex:c a ex:Person .");
            run(&store, &update, &registry("", AT_MOST_ONE_MANAGER)).unwrap_or_else(|error| {
                panic!("{name} {silent} to a conforming target: {error:?}")
            });
            assert!(
                contents(&store, DST).len() >= 2,
                "{name}: the conforming copy landed"
            );
        }
        let store = seed(TWO_MANAGERS, ONE_MANAGER);
        run(
            &store,
            &format!("CLEAR {silent} GRAPH <{SRC}>"),
            &registry(AT_MOST_ONE_MANAGER, AT_MOST_ONE_MANAGER),
        )
        .expect("a CLEAR that leaves nothing to violate commits");
        assert!(contents(&store, SRC).is_empty());
    }
}
