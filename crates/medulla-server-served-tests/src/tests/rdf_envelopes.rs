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

/// Send `writes` as the envelopes of one request of worker 1.
async fn send(
    state: &Arc<RwLock<ServerState>>,
    id: u64,
    writes: &[Method],
) -> Vec<ChangeEnvelopeOutcome> {
    send_as(state, id, "worker1", writes).await
}

async fn send_as(
    state: &Arc<RwLock<ServerState>>,
    id: u64,
    writer: &str,
    writes: &[Method],
) -> Vec<ChangeEnvelopeOutcome> {
    use medulla_server_graph_served_methods::dispatch::change_envelope_draft::tests::draft_for;
    let tenant = test_claims(writer).tenant;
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
            }]
            .into();
            draft.content_version.object_id = name.clone();
            draft.policies[0].object_id = name;
            draft
        })
        .collect();
    let method = Method::ApplyChangeEnvelopeDrafts { drafts };
    let response = dispatch_on_heap(state, request(id, "__commons__", Some(writer), method)).await;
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

/// Writes that depend on each other at random: values that come, go and come back on a few nodes
/// that also point at each other, and terms with the measures that name them.
fn random(seed: u64) -> Vec<Method> {
    let mut state = seed;
    let mut next = |below: u64| {
        state = state
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (state >> 33) % below
    };
    let mut writes = Vec::new();
    for step in 0..24 {
        let lines: Vec<String> = (0..1 + next(4))
            .map(|_| {
                let (one, other) = (next(6), next(6));
                match next(3) {
                    0 => format!("<urn:n:{one}> <urn:p:label> \"{other}\" ."),
                    1 => format!("<urn:n:{one}> <urn:p:of> <urn:n:{other}> ."),
                    _ => format!("<urn:n:{one}> <urn:p:in> <urn:n:{other}> ."),
                }
            })
            .collect();
        let name = format!("r{step}");
        match next(4) {
            0 => writes.push(remove(&lines.join("\n"))),
            1 => writes.extend([term(&name), metric(&name, &name)]),
            _ => writes.push(add(lines.join("\n"))),
        }
    }
    writes
}

/// The rows do not depend on how many threads help, down to none.
// spec: MEDULLA-TYPED-PACKS-R106.19
#[tokio::test(flavor = "multi_thread")]
async fn random_envelopes_leave_what_they_leave_one_after_the_other_on_any_number_of_threads() {
    use medulla_h_sparql::rdf::Helpers;
    let _env_read_lock = medulla_kernel::crypto::acquire_test_env_read_lock().await;
    for seed in 1..=6 {
        let writes = random(seed);
        for left in [0, 1, usize::MAX] {
            let most = Helpers::take(usize::MAX).count();
            let kept = Helpers::take(most.saturating_sub(left));
            let free = most - kept.count();
            let (together, apart) = both(&writes).await;
            assert_eq!(together, apart, "seed {seed}, {free} helpers");
            drop(kept);
        }
    }
}

/// A large write to one graph keeps no thread of the runtime: with a single one, reads of another
/// graph are answered while it is evaluated.
// spec: MEDULLA-TYPED-PACKS-R106.19
#[tokio::test(flavor = "multi_thread", worker_threads = 1)]
async fn a_large_write_lets_the_readers_of_other_graphs_through() {
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    let _env_read_lock = medulla_kernel::crypto::acquire_test_env_read_lock().await;
    let state = multi_tenant_state().await;
    let (writing, answered) = (
        Arc::new(AtomicBool::new(true)),
        Arc::new(AtomicUsize::new(0)),
    );
    let writer = tokio::spawn({
        let (state, writing) = (Arc::clone(&state), Arc::clone(&writing));
        async move {
            let results = send(&state, 780, &[large("a"), large("b")]).await;
            writing.store(false, Ordering::SeqCst);
            assert_eq!(refusals(&results), [""; 0]);
        }
    });
    let reader = tokio::spawn({
        let (state, answered) = (Arc::clone(&state), Arc::clone(&answered));
        async move {
            for id in 1_000.. {
                let read = request(id, "agent:worker1", Some("worker1"), Method::NodeCount);
                assert_ok(&dispatch_on_heap(&state, read).await);
                if !writing.load(Ordering::SeqCst) {
                    break;
                }
                answered.fetch_add(1, Ordering::SeqCst);
            }
        }
    });
    writer.await.unwrap();
    reader.await.unwrap();
    // Without it the reader has its turn only where the write waits by itself.
    let answered = answered.load(Ordering::SeqCst);
    println!("{answered} reads while the large write ran");
    assert!(answered > 100, "{answered}");
}

/// 6,000 triples.
fn large(name: &str) -> Method {
    let lines: Vec<String> = (0..3_000)
        .map(|at| {
            format!(
                "<urn:{name}:{at}> <urn:p:label> \"{name} {at}\" .\n\
                 <urn:{name}:{at}> <urn:p:of> <urn:{name}> ."
            )
        })
        .collect();
    add(lines.join("\n"))
}

/// An ordinary large write is evaluated under the lane of its graph, so it loses its race only to
/// a small write between its version and the lane. Small writes that come twice in the time a
/// large one takes would beat each of them if its evaluation were in that window.
// spec: MEDULLA-TYPED-PACKS-R106.19
#[tokio::test(flavor = "multi_thread")]
async fn a_large_write_gets_through_beside_small_ones() {
    let _env_read_lock = medulla_kernel::crypto::acquire_test_env_read_lock().await;
    let state = multi_tenant_state().await;
    let started = std::time::Instant::now();
    assert_eq!(refusals(&send(&state, 789, &[large("a")]).await), [""; 0]);
    let alone = started.elapsed();
    let small = tokio::spawn({
        let state = Arc::clone(&state);
        async move {
            for id in 2_000.. {
                let write = add(format!("<urn:small:{id}> <urn:p:label> \"{id}\" ."));
                let written = request(id, "__commons__", Some("worker1"), write);
                assert_ok(&dispatch_on_heap(&state, written).await);
                tokio::time::sleep(alone / 2).await;
            }
        }
    });
    let mut lost = 0;
    while lost < 20 {
        let results = send(&state, 790 + lost, &[large("b")]).await;
        let refused = refusals(&results);
        if refused.is_empty() {
            break;
        }
        println!("{refused:?}");
        lost += 1;
    }
    small.abort();
    println!("lost {lost} races, one alone takes {alone:?}");
    assert!(lost < 20);
}

/// The rows of a write are judged by the rights its writer has when the write is made, not by
/// those it had when it began to wait.
// spec: MEDULLA-TYPED-PACKS-R106.19
#[tokio::test(flavor = "multi_thread")]
async fn a_right_that_is_taken_away_while_a_write_waits_does_not_count() {
    use medulla_identity_core_types::acl::{AgentIdentity, AgentRole};
    use medulla_server_api_knob_config::routed_write_coalescer::lock_graph;
    let _env_read_lock = medulla_kernel::crypto::acquire_test_env_read_lock().await;
    let state = multi_tenant_state().await;
    // A row that worker2 keeps to itself; only the System identity may change it as well.
    let note = serde_json::json!({ "type": "Note", "_shared_scope": "private" });
    let note = Method::AddNode {
        node_id: "<urn:own>".to_string(),
        properties_msgpack: rmp_serde::to_vec_named(&note).unwrap(),
    };
    let made = request(800, "__commons__", Some("worker2"), note);
    assert_ok(&dispatch_on_heap(&state, made).await);
    let (nodes, edges, _) = rows(&state).await;
    let bare = (nodes, edges);
    let own = add("<urn:own> <urn:p:label> \"mine\" .");
    assert_eq!(
        refusals(&send_as(&state, 801, "worker2", &[own]).await),
        [""; 0]
    );
    let left = || async {
        let (nodes, edges, _) = rows(&state).await;
        (nodes, edges)
    };
    let kept = left().await;
    assert_ne!(kept, bare, "the write leaves a row");
    let role = |role: AgentRole| {
        let state = Arc::clone(&state);
        async move {
            let mut state = state.write().await;
            state.isolation.register_agent(AgentIdentity {
                agent_id: "worker1".to_string(),
                role,
                teams: vec!["alpha".to_string()],
                roles: vec!["commons-user".to_string()],
            });
        }
    };
    let change = remove("<urn:own> <urn:p:label> \"mine\" .");
    let as_agent = send(&state, 802, std::slice::from_ref(&change)).await;
    assert_eq!(left().await, kept, "{as_agent:?}");

    role(AgentRole::System).await;
    let lane = lock_graph("__commons__").await;
    let waiting = tokio::spawn({
        let (state, change) = (Arc::clone(&state), change.clone());
        async move { send(&state, 803, &[change]).await }
    });
    tokio::time::sleep(std::time::Duration::from_millis(300)).await;
    assert!(!waiting.is_finished());
    role(AgentRole::Agent).await;
    drop(lane);
    let late = waiting.await.unwrap();
    assert_eq!(left().await, kept, "{late:?}");
    assert_eq!(refusals(&late).len(), refusals(&as_agent).len());

    role(AgentRole::System).await;
    let written = send(&state, 804, &[change]).await;
    assert_eq!(refusals(&written), [""; 0]);
    assert_ne!(left().await, kept);
}
