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
            }];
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
    use medulla_resource::side_by_side::Helpers;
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
            for id in 2_000..=u64::MAX {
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
    // The write was admitted for the System identity, so it is told that it lost this right; sent
    // again it is answered as every write of the agent.
    let told = refusals(&late);
    assert!(
        matches!(told[..], [text] if text.starts_with("WRITE_CONFLICT")),
        "{late:?}"
    );
    let again = send(&state, 805, std::slice::from_ref(&change)).await;
    assert_eq!(left().await, kept, "{again:?}");
    assert_eq!(refusals(&again), refusals(&as_agent));

    role(AgentRole::System).await;
    let written = send(&state, 804, &[change]).await;
    assert_eq!(refusals(&written), [""; 0]);
    assert_ne!(left().await, kept);
}

/// Make worker 1 the `System` identity that writes the catalogs.
async fn catalogs() -> Arc<RwLock<ServerState>> {
    use medulla_identity_core_types::acl::{AgentIdentity, AgentRole};
    let state = multi_tenant_state().await;
    state.write().await.isolation.register_agent(AgentIdentity {
        agent_id: "worker1".to_string(),
        role: AgentRole::System,
        teams: Vec::new(),
        roles: vec!["commons-user".to_string()],
    });
    state
}

/// The answer of one group of catalogs, evaluated `early` or under the lane.
async fn catalog(
    state: Arc<RwLock<ServerState>>,
    id: u64,
    writes: Vec<Method>,
    early: bool,
) -> Vec<String> {
    use medulla_kernel::kernel::dispatch_support::{with_marked_row_work, MarkedRowWork};
    use medulla_server_api_knob_config::routed_write_coalescer::before_the_lane;
    let work = with_marked_row_work(MarkedRowWork::ConnectorCatalog, async {
        send(&state, id, &writes).await
    });
    let results = if early {
        before_the_lane(work).await
    } else {
        work.await
    };
    refusals(&results).into_iter().map(str::to_string).collect()
}

/// What `groups` leave and answer when all are evaluated before one of them is written.
async fn overlapping(groups: &[Vec<Method>]) -> (Rows, Vec<Vec<String>>) {
    use medulla_server_api_knob_config::routed_write_coalescer::lock_graph;
    let state = catalogs().await;
    let lane = lock_graph("__commons__").await;
    let mut waiting = Vec::new();
    for (id, group) in (900..).zip(groups) {
        waiting.push(tokio::spawn(catalog(
            Arc::clone(&state),
            id,
            group.clone(),
            true,
        )));
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    }
    drop(lane);
    let mut answers = Vec::new();
    for one in waiting {
        answers.push(one.await.unwrap());
    }
    (rows(&state).await, answers)
}

/// The answers of `first` and of `second`, which is evaluated early and waits while `first` is
/// evaluated and written.
async fn written_meanwhile(
    state: &Arc<RwLock<ServerState>>,
    first: Vec<Method>,
    second: Vec<Method>,
) -> [Vec<String>; 2] {
    use medulla_server_api_knob_config::routed_write_coalescer::with_graph_lane;
    let (waiting, answer) = with_graph_lane("__commons__", async {
        let waiting = tokio::spawn(catalog(Arc::clone(state), 901, second, true));
        tokio::time::sleep(std::time::Duration::from_millis(300)).await;
        assert!(!waiting.is_finished());
        (waiting, catalog(Arc::clone(state), 900, first, false).await)
    })
    .await;
    [answer, waiting.await.unwrap()]
}

/// What `groups` leave and answer when each is evaluated after the one before it in `order` was
/// written.
async fn in_order(groups: &[Vec<Method>], order: &[usize]) -> (Rows, Vec<Vec<String>>) {
    let state = catalogs().await;
    let mut answers = vec![Vec::new(); groups.len()];
    for place in order {
        let id = 900 + *place as u64;
        answers[*place] = catalog(Arc::clone(&state), id, groups[*place].clone(), false).await;
    }
    (rows(&state).await, answers)
}

const ORDERS: [[usize; 3]; 6] = [
    [0, 1, 2],
    [0, 2, 1],
    [1, 0, 2],
    [1, 2, 0],
    [2, 0, 1],
    [2, 1, 0],
];

/// Three groups that were evaluated over the same state of the graph leave the rows, the version
/// and the refusals of an evaluation one after the other: the later ones find what the earlier
/// ones wrote.
async fn assert_as_in_order(groups: [Vec<Method>; 3], what: &str) {
    let early = overlapping(&groups).await;
    for order in ORDERS {
        if in_order(&groups, &order).await == early {
            return;
        }
    }
    let (rows, answers) = in_order(&groups, &ORDERS[0]).await;
    assert_eq!(early.1, answers, "{what}");
    assert_eq!(early.0, rows, "{what}");
}

// spec: MEDULLA-TYPED-PACKS-R106.30
#[tokio::test(flavor = "multi_thread")]
async fn catalogs_evaluated_early_leave_what_they_leave_one_after_the_other() {
    let _env_read_lock = medulla_kernel::crypto::acquire_test_env_read_lock().await;
    for seed in 1..=8 {
        let mut writes = random(seed);
        let last = writes.split_off(2 * writes.len() / 3);
        let middle = writes.split_off(writes.len() / 2);
        assert_as_in_order([writes, middle, last], &format!("seed {seed}")).await;
    }
}

/// A catalog that waits for its writer after it was evaluated keeps no other writer of the graph
/// waiting, and leaves what an evaluation after them leaves. One whose writer gives it up writes
/// nothing.
// spec: MEDULLA-TYPED-PACKS-R106.33
#[tokio::test(flavor = "multi_thread")]
async fn a_catalog_waits_for_its_writer_and_not_in_the_lane() {
    use medulla_kernel::kernel::dispatch_support::{with_marked_row_work, MarkedRowWork};
    use medulla_server_api_knob_config::routed_write_coalescer::before_the_lane_until;
    let _env_read_lock = medulla_kernel::crypto::acquire_test_env_read_lock().await;
    let waits = vec![
        term("revenue"),
        metric("half", "revenue"),
        add("<urn:x> <urn:p:label> \"one\" .\n<urn:x> <urn:p:of> <urn:y> ."),
        add("<urn:y> <urn:p:of> <urn:x> ."),
    ];
    let between = vec![add("<urn:x> <urn:p:label> \"two\" .")];
    let expected = in_order(&[waits.clone(), between.clone()], &[1, 0]).await.0;
    for refused in [false, true] {
        let state = catalogs().await;
        let (evaluated, reached) = tokio::sync::oneshot::channel();
        let (go, answer) = tokio::sync::oneshot::channel::<Result<(), String>>();
        let ready = Box::pin(async move {
            let _ = evaluated.send(());
            answer.await.map_err(|gone| gone.to_string())?
        });
        let waiting = tokio::spawn({
            let (state, waits) = (Arc::clone(&state), waits.clone());
            let work = async move { send(&state, 900, &waits).await };
            before_the_lane_until(
                ready,
                with_marked_row_work(MarkedRowWork::ConnectorCatalog, work),
            )
        });
        reached.await.unwrap();
        let bare = rows(&state).await;
        let other = catalog(Arc::clone(&state), 901, between.clone(), false).await;
        assert_eq!(other, [""; 0]);
        let with_other = rows(&state).await;
        assert_ne!(bare, with_other);
        assert!(!waiting.is_finished());
        if refused {
            go.send(Err("UNAVAILABLE: given up".to_string())).unwrap();
            let _ = waiting.await;
            assert_eq!(rows(&state).await, with_other);
        } else {
            go.send(Ok(())).unwrap();
            assert_eq!(refusals(&waiting.await.unwrap()), [""; 0]);
            assert_eq!(rows(&state).await, expected);
        }
    }
}

/// Two catalogs name one node, one takes away what another has just added, and one names a term
/// that only comes while it waits.
// spec: MEDULLA-TYPED-PACKS-R106.30
#[tokio::test(flavor = "multi_thread")]
async fn a_catalog_finds_what_another_wrote_while_it_waited() {
    let _env_read_lock = medulla_kernel::crypto::acquire_test_env_read_lock().await;
    let one = "<urn:x> <urn:p:label> \"one\" .\n<urn:x> <urn:p:of> <urn:y> .";
    let two = "<urn:x> <urn:p:label> \"two\" .\n<urn:y> <urn:p:of> <urn:x> .";
    for (what, groups) in [
        ("one name", [vec![add(one)], vec![add(two)], vec![add(one)]]),
        (
            "a withdrawal between",
            [vec![add(one)], vec![remove(one)], vec![add(two)]],
        ),
        (
            "a term that comes between",
            [
                vec![term("revenue")],
                vec![metric("half", "revenue")],
                vec![add(two)],
            ],
        ),
        (
            "a refusal that stays",
            [
                vec![metric("lost", "nowhere")],
                vec![add(one)],
                vec![metric("half", "revenue"), term("revenue")],
            ],
        ),
    ] {
        assert_as_in_order(groups, what).await;
    }
    // The term is there when its turn comes, although it was not when it was evaluated.
    let state = catalogs().await;
    let answers = written_meanwhile(
        &state,
        vec![term("revenue")],
        vec![metric("half", "revenue")],
    );
    assert_eq!(answers.await, [[""; 0], [""; 0]]);
}

/// A right that is given to somebody else while catalogs wait has each of them evaluated again, and
/// they leave the same.
// spec: MEDULLA-TYPED-PACKS-R106.30
#[tokio::test(flavor = "multi_thread")]
async fn a_policy_that_changes_while_catalogs_wait_leaves_the_same_rows() {
    use medulla_identity_core_types::acl::{Grant, GrantEffect, RbacAction, ResourceSelector};
    let _env_read_lock = medulla_kernel::crypto::acquire_test_env_read_lock().await;
    let groups = [
        vec![term("revenue"), add("<urn:x> <urn:p:label> \"one\" .")],
        vec![metric("half", "revenue")],
    ];
    let state = catalogs().await;
    let changed = async {
        let answers = written_meanwhile(&state, groups[0].clone(), groups[1].clone());
        let grant = async {
            tokio::time::sleep(std::time::Duration::from_millis(150)).await;
            state.write().await.isolation.add_grant(Grant {
                role: "somebody-else".to_string(),
                resource: ResourceSelector::Graph("elsewhere".to_string()),
                action: RbacAction::Read,
                effect: GrantEffect::Allow,
            });
        };
        tokio::join!(answers, grant).0
    };
    assert_eq!(changed.await, [[""; 0], [""; 0]]);
    assert_eq!(rows(&state).await, in_order(&groups, &[0, 1]).await.0);
}

/// An end between two groups leaves the first one whole and nothing of the others, whose
/// evaluation was only in memory. Asked again they leave what they leave without the end.
// spec: MEDULLA-TYPED-PACKS-R106.30
#[tokio::test(flavor = "multi_thread")]
async fn an_end_between_two_groups_leaves_the_first_one_only() {
    use medulla_server_api_knob_config::routed_write_coalescer::lock_graph;
    let _env_read_lock = medulla_kernel::crypto::acquire_test_env_read_lock().await;
    let groups = [
        vec![term("revenue"), add("<urn:x> <urn:p:label> \"one\" .")],
        vec![metric("half", "revenue")],
        vec![add("<urn:x> <urn:p:label> \"two\" .")],
    ];
    let state = catalogs().await;
    let first = catalog(Arc::clone(&state), 900, groups[0].clone(), false).await;
    assert_eq!(first, [""; 0]);
    let after_the_first = rows(&state).await;
    let lane = lock_graph("__commons__").await;
    for (id, group) in (901..).zip(&groups[1..]) {
        let cut = tokio::spawn(catalog(Arc::clone(&state), id, group.clone(), true));
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        assert!(!cut.is_finished());
        cut.abort();
        assert!(cut.await.unwrap_err().is_cancelled());
    }
    drop(lane);
    assert_eq!(rows(&state).await, after_the_first);
    for (id, group) in (901..).zip(&groups[1..]) {
        let again = catalog(Arc::clone(&state), id, group.clone(), true).await;
        assert_eq!(again, [""; 0]);
    }
    assert_eq!(rows(&state).await, in_order(&groups, &[0, 1, 2]).await.0);
}

/// The right to write a catalog is that of the moment it is written.
// spec: MEDULLA-TYPED-PACKS-R106.30
#[tokio::test(flavor = "multi_thread")]
async fn a_right_withdrawn_from_a_catalog_that_waits_counts() {
    use medulla_identity_core_types::acl::{AgentIdentity, AgentRole};
    use medulla_server_api_knob_config::routed_write_coalescer::lock_graph;
    let _env_read_lock = medulla_kernel::crypto::acquire_test_env_read_lock().await;
    let state = catalogs().await;
    let asset = "<urn:arbora:asset:files:tool:read> <urn:p:label> \"read\" .";
    let before = rows(&state).await;
    let lane = lock_graph("__commons__").await;
    let waiting = tokio::spawn(catalog(Arc::clone(&state), 950, vec![add(asset)], true));
    tokio::time::sleep(std::time::Duration::from_millis(300)).await;
    assert!(!waiting.is_finished());
    state.write().await.isolation.register_agent(AgentIdentity {
        agent_id: "worker1".to_string(),
        role: AgentRole::Agent,
        teams: Vec::new(),
        roles: vec!["commons-user".to_string()],
    });
    drop(lane);
    let refused = waiting.await.unwrap();
    assert_eq!(refused.len(), 1, "{refused:?}");
    assert_eq!(rows(&state).await, before);
}
