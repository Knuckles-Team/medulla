//! The RDF envelopes of one commit are evaluated side by side, and leave what they leave when
//! each is committed by itself, one after the other (MEDULLA-TYPED-PACKS-R106.13).

use super::*;
use medulla_protocol_types::mutation_batch::MutationOperation;
use medulla_protocol_types_result_contract::result_contract::transactions::{
    ChangeEnvelopeBatch, ChangeEnvelopeOutcome,
};

const CAT: &str = "https://knuckles-team.github.io/ontology/catalog#";

fn add(ntriples: impl Into<String>) -> Method {
    Method::AddTriples {
        turtle: String::new(),
        ntriples: ntriples.into(),
        nquads: String::new(),
        trig: String::new(),
        replace_named: false,
    }
}

fn remove(ntriples: &str) -> Method {
    Method::RemoveTriples {
        turtle: String::new(),
        ntriples: ntriples.to_string(),
    }
}

fn term(label: &str) -> Method {
    add(format!(
        "<urn:term:{label}> <http://www.w3.org/1999/02/22-rdf-syntax-ns#type> <{CAT}CatalogGlossaryTerm> .\n\
         <urn:term:{label}> <http://www.w3.org/2004/02/skos/core#prefLabel> \"{label}\" .\n\
         <urn:term:{label}> <{CAT}definesClass> <urn:class:{label}> ."
    ))
}

fn metric(name: &str, label: &str) -> Method {
    add(format!(
        "<urn:metric:{name}> <{CAT}metricFormula> \"{{term:{label}}} / 2\" ."
    ))
}

/// Send `writes` as the envelopes of one request.
async fn send(
    state: &Arc<RwLock<ServerState>>,
    id: u64,
    writes: &[Method],
) -> Vec<ChangeEnvelopeOutcome> {
    use medulla_server_graph_served_methods::dispatch::change_envelope_draft::tests::draft_for;
    let tenant = test_claims("worker1").tenant;
    let drafts = writes
        .iter()
        .enumerate()
        .map(|(place, write)| {
            let mut draft = draft_for(&tenant, serde_json::json!({"type": "Document"}));
            let name = format!("envelope:{id}:{place}");
            draft.envelope_id = name.clone();
            draft.mutation.batch_id = name.clone();
            draft.mutation.operations = vec![MutationOperation {
                method: write.clone(),
                ..draft.mutation.operations[0].clone()
            }];
            draft.content_version.object_id = name.clone();
            draft.policies[0].object_id = name;
            draft
        })
        .collect();
    let method = Method::ApplyChangeEnvelopeDrafts { drafts };
    let response =
        dispatch_on_heap(state, request(id, "__commons__", Some("worker1"), method)).await;
    assert_ok(&response);
    let Some(ResultPayload::Json(answer)) = response.result else {
        panic!("a batch answers with its results: {response:?}");
    };
    serde_json::from_value::<ChangeEnvelopeBatch>(answer)
        .unwrap()
        .results
}

fn refusals(results: &[ChangeEnvelopeOutcome]) -> Vec<&str> {
    results
        .iter()
        .filter_map(|result| match result {
            ChangeEnvelopeOutcome::Conflict(conflict) => Some(conflict.error.as_str()),
            _ => None,
        })
        .collect()
}

type Rows = (Vec<(String, Vec<u8>)>, Vec<(String, String, Vec<u8>)>, u64);

/// Every row of the graph with its bytes, and the version of the graph.
async fn rows(state: &Arc<RwLock<ServerState>>) -> Rows {
    let core = {
        let state = state.read().await;
        state.registry.get("__commons__").unwrap().core.clone()
    };
    let mut nodes: Vec<_> = core
        .node_ids()
        .into_iter()
        .map(|id| {
            let properties = core.get_node_properties(&id).unwrap();
            (id, properties)
        })
        .collect();
    let mut edges = core.get_edges();
    nodes.sort();
    edges.sort();
    (nodes, edges, core.version())
}

/// What `writes` leave in one commit, and what they leave in a commit each.
async fn both(writes: &[Method]) -> (Rows, Rows) {
    let (together, apart) = (multi_tenant_state().await, multi_tenant_state().await);
    let results = send(&together, 700, writes).await;
    assert_eq!(refusals(&results), [""; 0], "{results:?}");
    for (id, write) in (700..).zip(writes) {
        let results = send(&apart, id, std::slice::from_ref(write)).await;
        assert_eq!(refusals(&results), [""; 0], "{write:?}");
    }
    (rows(&together).await, rows(&apart).await)
}

// spec: MEDULLA-TYPED-PACKS-R106.13
#[tokio::test(flavor = "multi_thread")]
async fn a_batch_leaves_what_its_envelopes_leave_one_after_the_other() {
    let _env_read_lock = medulla_kernel::crypto::acquire_test_env_read_lock().await;
    let pack = |name: &str| {
        let lines: Vec<String> = (0..20)
            .map(|tool| {
                format!(
                    "<urn:{name}:{tool}> <urn:p:of> <urn:{name}> .\n\
                     <urn:{name}:{tool}> <urn:p:owner> <urn:owner> .\n\
                     <urn:{name}:{tool}> <urn:p:label> \"{name} {tool}\" ."
                )
            })
            .collect();
        add(lines.join("\n"))
    };
    let writes = [
        // Rows of their own beside one node they share.
        pack("a"),
        pack("b"),
        pack("c"),
        // A row an earlier one adds, asked for by its name and found by a look over a label.
        add("<urn:a:1> <urn:p:label> \"another\" ."),
        term("revenue"),
        metric("half", "revenue"),
        // A row an earlier one takes away, and adds again.
        remove("<urn:b:2> <urn:p:owner> <urn:owner> .\n<urn:b:2> <urn:p:label> \"b 2\" ."),
        add("<urn:b:2> <urn:p:owner> <urn:owner:2> ."),
        remove("<urn:b:2> <urn:p:owner> <urn:owner:2> .\n<urn:b:2> <urn:p:of> <urn:b> ."),
        add("<urn:b:2> <urn:p:label> \"back\" .\n<urn:b:2> <urn:p:of> <urn:b> ."),
        // What is there already.
        pack("c"),
    ];
    let (together, apart) = both(&writes).await;
    assert_eq!(together, apart);
    assert!(together.0.iter().any(|(id, _)| id == "<urn:c:19>"));
}

/// A refusal is the one the envelope gets after the ones before it, and nothing is written.
// spec: MEDULLA-TYPED-PACKS-R106.13
#[tokio::test(flavor = "multi_thread")]
async fn a_batch_is_refused_for_the_envelope_that_is_refused_in_order() {
    let _env_read_lock = medulla_kernel::crypto::acquire_test_env_read_lock().await;
    let state = multi_tenant_state().await;
    let before = rows(&state).await;
    let writes = [
        add("<urn:x> <urn:p> <urn:y> ."),
        metric("half", "revenue"),
        term("revenue"),
    ];
    let results = send(&state, 720, &writes).await;
    let refused = refusals(&results);
    assert_eq!(refused.len(), 3, "{results:?}");
    assert!(refused[1].contains("METRIC_TERM_UNRESOLVED"), "{refused:?}");
    for place in [0, 2] {
        assert!(refused[place].starts_with("ABORTED_ATOMIC_GRAPH_BATCH"));
    }
    assert_eq!(rows(&state).await, before);
}

/// Each envelope reads what the one before it wrote, for more envelopes than there are rounds of
/// evaluations side by side.
fn chain() -> Vec<Method> {
    let mut writes = Vec::new();
    for step in 0..12 {
        writes.push(add(format!(
            "<urn:chain> <urn:p:label> \"{step}\" .\n<urn:chain> <urn:p:of> <urn:link:{step}> ."
        )));
        if step > 0 {
            let last = step - 1;
            writes.push(remove(&format!(
                "<urn:chain> <urn:p:label> \"{last}\" .\n<urn:chain> <urn:p:of> <urn:link:{last}> ."
            )));
        }
        writes.push(term(&format!("t{step}")));
        writes.push(metric(&format!("m{step}"), &format!("t{step}")));
    }
    writes
}

// spec: MEDULLA-TYPED-PACKS-R106.19
#[tokio::test(flavor = "multi_thread")]
async fn a_long_chain_of_envelopes_leaves_what_they_leave_one_after_the_other() {
    let _env_read_lock = medulla_kernel::crypto::acquire_test_env_read_lock().await;
    let (together, apart) = both(&chain()).await;
    assert_eq!(together, apart);

    // The last one of the chain is refused as it is after the others, and takes them with it.
    let state = multi_tenant_state().await;
    let before = rows(&state).await;
    let mut writes = chain();
    writes.push(metric("lost", "nowhere"));
    let results = send(&state, 740, &writes).await;
    let refused = refusals(&results);
    assert_eq!(refused.len(), writes.len(), "{results:?}");
    let last = refused[writes.len() - 1];
    assert!(last.contains("METRIC_TERM_UNRESOLVED"), "{refused:?}");
    assert_eq!(rows(&state).await, before);
}

/// Of several wrong envelopes the first one in order is reported, each time.
// spec: MEDULLA-TYPED-PACKS-R106.19
#[tokio::test(flavor = "multi_thread")]
async fn the_first_wrong_envelope_in_order_is_the_one_reported() {
    let _env_read_lock = medulla_kernel::crypto::acquire_test_env_read_lock().await;
    let state = multi_tenant_state().await;
    let before = rows(&state).await;
    let writes = [
        add("<urn:x> <urn:p> <urn:y> ."),
        // Its term comes with a later envelope, so it is missing here.
        metric("early", "revenue"),
        add("<urn:x> <urn:p> <urn:z> ."),
        term("revenue"),
        metric("half", "revenue"),
        metric("lost", "nowhere"),
    ];
    for id in 760..768 {
        let results = send(&state, id, &writes).await;
        let refused = refusals(&results);
        assert_eq!(refused.len(), writes.len(), "{results:?}");
        for (place, refusal) in refused.iter().enumerate() {
            // The others name the place of the first one and its reason.
            let own = refusal.starts_with("METRIC_TERM_UNRESOLVED");
            assert_eq!(own, place == 1, "{place}: {refusal}");
            assert!(own || refusal.contains("sibling envelope 1 "), "{refusal}");
        }
    }
    assert_eq!(rows(&state).await, before);
}

/// Two envelopes that write the same row: the later one finds what the earlier one left.
// spec: MEDULLA-TYPED-PACKS-R106.19
#[tokio::test(flavor = "multi_thread")]
async fn envelopes_that_write_the_same_row_follow_each_other() {
    let _env_read_lock = medulla_kernel::crypto::acquire_test_env_read_lock().await;
    let one = "<urn:x> <urn:p:label> \"one\" .\n<urn:x> <urn:p:of> <urn:y> .";
    let two = "<urn:x> <urn:p:label> \"two\" .\n<urn:y> <urn:p:of> <urn:x> .";
    for writes in [
        [add(one), add(two), add(one)],
        [add(one), remove(one), add(two)],
        [add(two), add(one), remove(one)],
    ] {
        let (together, apart) = both(&writes).await;
        assert_eq!(together, apart);
    }
}
