//! A traversal chain over IRI predicates (MEDULLA-DECISION-ENGINE-R814.7): UQL binds no
//! variables, so "the prompts of the tasks that share a required capability with task Y" is
//! one `TRAVERSE` chain whose predicates are back-quoted IRIs.

use medulla_exec::exec::execute;
use medulla_exec_incremental::exec::PlanCtx;
use medulla_graph_core::graph::GraphCore;
use medulla_semantic_index::semantic::SemanticStore;
use serde_json::json;

const CORE: &str = "https://example.test/core#";

fn blob(value: serde_json::Value) -> Vec<u8> {
    rmp_serde::to_vec_named(&value).unwrap()
}

// spec: MEDULLA-DECISION-ENGINE-R814.7
#[test]
fn a_quoted_iri_chain_finds_the_prompts_of_tasks_sharing_a_capability() {
    let core = GraphCore::new();
    for id in [
        "<urn:task:y>",
        "<urn:task:t>",
        "<urn:task:other>",
        "<urn:cap:need>",
        "<urn:cap:else>",
        "<urn:prompt:p>",
        "<urn:prompt:q>",
    ] {
        core.add_node(id.into(), blob(json!({ "type": "Thing" })));
    }
    for (from, to, relationship) in [
        ("<urn:task:y>", "<urn:cap:need>", "requiresCapability"),
        ("<urn:task:t>", "<urn:cap:need>", "requiresCapability"),
        ("<urn:task:other>", "<urn:cap:else>", "requiresCapability"),
        ("<urn:prompt:p>", "<urn:task:t>", "systemPromptFor"),
        ("<urn:prompt:q>", "<urn:task:other>", "systemPromptFor"),
    ] {
        core.add_edge(
            from.into(),
            to.into(),
            blob(json!({ "relationship": format!("{CORE}{relationship}") })),
        )
        .unwrap();
    }
    let text = format!(
        "MATCH () WHERE id = '<urn:task:y>' \
         |> TRAVERSE -[:`{CORE}requiresCapability`]-> \
         |> TRAVERSE <-[:`{CORE}requiresCapability`]- \
         |> TRAVERSE <-[:`{CORE}systemPromptFor`]-"
    );
    let plan = medulla_uql::parse(&text).unwrap();
    assert_eq!(medulla_uql::parse(&plan.to_uql().unwrap()).unwrap(), plan);
    let view = core.analysis_snapshot();
    let semantic = SemanticStore::new();
    let rows = execute(&plan, &PlanCtx::new(&view, &semantic)).unwrap();
    assert_eq!(rows.ids(), vec!["<urn:prompt:p>".to_string()]);
}
