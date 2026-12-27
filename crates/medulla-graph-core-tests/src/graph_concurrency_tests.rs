// Phase C-B: the split-lock store exists FOR multi-writer concurrency, so it
// must be validated under real thread contention (not just the single-threaded
// correctness tests above). These tests run many writers/readers against ONE
// `Arc<GraphCore>` and assert the core invariants hold: no panic/deadlock,
// every write lands, and topology membership always agrees with the property
// maps (each mutation is atomic under the topology write guard).
use crate::test_threads::BoundedThreads;
use crate::test_threads::StartGate;
use medulla_graph_core::graph::*;
use std::sync::Arc;

fn pbytes(i: usize) -> Vec<u8> {
    rmp_serde::to_vec_named(&serde_json::json!({"type": "Code", "i": i})).unwrap()
}

#[test]
fn concurrent_add_nodes_all_land() {
    let core = Arc::new(GraphCore::new());
    let (writers, per) = (8usize, 500usize);
    let mut workers = BoundedThreads::new("concurrent add_node writers + readers", writers + 4);
    for w in 0..writers {
        let c = core.clone();
        workers.spawn(move || {
            for k in 0..per {
                c.add_node(format!("w{w}_n{k}"), pbytes(k));
            }
        });
    }
    // Readers hammer the topology + property maps concurrently with writers —
    // property reads take no topology lock, so they must never deadlock or
    // observe a torn map.
    for _ in 0..4 {
        let c = core.clone();
        workers.spawn(move || {
            for _ in 0..2000 {
                let _ = c.node_count();
                let _ = c.get_nodes_arc().len();
            }
        });
    }
    workers.finish();
    assert_eq!(core.node_count(), writers * per);
    // node_map (topology) and node_properties (DashMap) agree on cardinality.
    assert_eq!(core.get_nodes_arc().len(), writers * per);
}

/// Verifies MEDULLA-DURABLE-KERNEL-R064.6: a row written while the label index is being built is in
/// the index, also after later writes that keep it.
// spec: MEDULLA-DURABLE-KERNEL-R064.6
#[test]
fn a_row_written_while_the_label_index_is_built_is_in_it() {
    fn write(core: &GraphCore, id: &str) {
        core.add_node(id.into(), pbytes(0));
        let mut change = medulla_graph_core::index::ChangeSet::new();
        change
            .added_nodes
            .push(medulla_graph_core::index::NodeChange::with_properties(
                id.into(),
                pbytes(0),
            ));
        core.maintain_indexes_at(&change, core.version() + 1, 1, 0);
        core.mark_dirty();
    }
    let core = Arc::new(GraphCore::new());
    for i in 0..500 {
        core.add_node(format!("old-{i}"), pbytes(i));
    }
    core.mark_dirty();
    // The scan takes the rows in the order of this iteration, so it stops at the last one while
    // that is held here, and every other row is behind it.
    let last = core
        .image()
        .node_properties
        .iter()
        .last()
        .unwrap()
        .key()
        .clone();
    let image = core.image();
    let held = image.node_properties.get_mut(&last).unwrap();
    let passed = (0..)
        .map(|i| format!("new-{i}"))
        .find(|id| !core.image().node_properties.try_get(id).is_locked())
        .unwrap();
    let mut threads = BoundedThreads::new("label index build and a write", 2);
    let reader = Arc::clone(&core);
    threads.spawn(move || {
        reader.get_nodes_by_label("Code", 0);
    });
    while core.index_rebuilds() == 0 {
        std::thread::yield_now();
    }
    let pause = std::time::Duration::from_millis(100);
    std::thread::sleep(pause);
    let (writer, id) = (Arc::clone(&core), passed.clone());
    threads.spawn(move || write(&writer, &id));
    while !core.image().node_properties.contains_key(&passed) {
        std::thread::yield_now();
    }
    std::thread::sleep(pause);
    drop(held);
    threads.finish();
    write(&core, "later");
    let ids: Vec<String> = core
        .get_nodes_by_label("Code", 0)
        .into_iter()
        .map(|(id, _)| id)
        .collect();
    assert!(ids.contains(&passed), "{passed} is missing");
    assert!(ids.contains(&"later".to_string()));
    assert_eq!(ids.len(), 502);
}

#[test]
fn concurrent_create_if_absent_has_exactly_one_winner() {
    let core = Arc::new(GraphCore::new());
    let writers = 16usize;
    let gate = Arc::new(StartGate::default());
    let mut contenders = BoundedThreads::new("create_node_if_absent contenders", writers);
    for writer in 0..writers {
        let core = Arc::clone(&core);
        let gate = Arc::clone(&gate);
        contenders.spawn(move || {
            gate.wait("create_node_if_absent contender start line");
            (
                writer,
                core.create_node_if_absent("shared".to_string(), pbytes(writer)),
            )
        });
    }
    gate.open();
    let outcomes = contenders.finish();
    let winners: Vec<_> = outcomes
        .iter()
        .filter_map(|(writer, created)| created.then_some(*writer))
        .collect();
    assert_eq!(winners.len(), 1, "exactly one atomic create may succeed");
    assert_eq!(core.node_count(), 1);
    let stored = core.get_node_properties("shared").unwrap();
    let stored = medulla_types::msgpack::decode_property_value(&stored).unwrap();
    assert_eq!(
        stored.get("i").and_then(serde_json::Value::as_u64),
        Some(winners[0] as u64),
        "losers must not overwrite the winning properties"
    );
}

#[test]
fn concurrent_add_edges_and_snapshot_consistent() {
    let core = Arc::new(GraphCore::new());
    let n = 200usize;
    for i in 0..n {
        core.add_node(format!("n{i}"), pbytes(i));
    }
    let threads = 8usize;
    let mut workers = BoundedThreads::new("add_edge writers + snapshotter", threads + 1);
    for t in 0..threads {
        let c = core.clone();
        workers.spawn(move || {
            for i in 0..n - 1 {
                if i % threads == t {
                    let _ = c.add_edge(format!("n{i}"), format!("n{}", i + 1), pbytes(i));
                }
            }
        });
    }
    // A snapshotter runs concurrently: snapshot() holds the topology read lock,
    // so every snapshot it produces is an internally consistent point-in-time.
    let c = core.clone();
    workers.spawn(move || {
        for _ in 0..100 {
            let s = c.snapshot();
            assert!(s.nodes.len() <= n);
        }
    });
    workers.finish();
    assert_eq!(core.edge_count(), n - 1);
}

#[test]
fn concurrent_remove_add_keeps_membership_consistent() {
    // The classic resurrection/dangle hazard: interleaved add+remove of the
    // SAME id. Each op is atomic under the topology write guard, so at
    // quiescence topology membership must equal property membership — never a
    // live node index without properties, nor an orphan property.
    let core = Arc::new(GraphCore::new());
    core.add_node("x".into(), pbytes(0));
    let mut workers = BoundedThreads::new("interleaved add/remove of one id", 6);
    for t in 0..6usize {
        let c = core.clone();
        workers.spawn(move || {
            for k in 0..1000usize {
                if (t + k) % 2 == 0 {
                    c.add_node("x".into(), pbytes(k));
                } else {
                    c.remove_node("x".into());
                }
            }
        });
    }
    workers.finish();
    assert_eq!(
        core.has_node("x"),
        core.get_node_properties("x").is_some(),
        "topology and property membership must agree at quiescence"
    );
}

#[test]
fn concurrent_property_reads_during_topology_writes() {
    // Property reads (DashMap, no topology lock) must run concurrently with
    // structural writers without deadlock and only ever see whole values.
    let core = Arc::new(GraphCore::new());
    for i in 0..100usize {
        core.add_node(format!("n{i}"), pbytes(i));
    }
    let stop = Arc::new(std::sync::atomic::AtomicBool::new(false));
    // Structural churn: add/remove a moving id set until the readers are done.
    let mut churn = BoundedThreads::new("structural churn writer", 1);
    {
        let c = core.clone();
        let s = stop.clone();
        churn.spawn(move || {
            let mut k = 1000usize;
            while !s.load(std::sync::atomic::Ordering::Relaxed) {
                c.add_node(format!("n{k}"), pbytes(k));
                c.remove_node(format!("n{}", k - 1));
                k += 1;
            }
        });
    }
    // Readers decode whatever they find — a torn blob would fail to decode.
    let mut readers = BoundedThreads::new("property readers during churn", 6);
    for _ in 0..6 {
        let c = core.clone();
        readers.spawn(move || {
            for _ in 0..5000 {
                for i in 0..100usize {
                    if let Some(b) = c.get_node_properties(&format!("n{i}")) {
                        assert!(medulla_types::msgpack::decode_property_value(&b).is_ok());
                    }
                }
            }
        });
    }
    readers.finish();
    stop.store(true, std::sync::atomic::Ordering::Relaxed);
    churn.finish();
}

#[test]
fn memory_estimate_grows_with_nodes_and_shrinks_on_eviction() {
    let core = GraphCore::new();
    assert_eq!(core.memory_estimate(), 0, "empty graph estimates 0 bytes");

    for i in 0..100usize {
        core.add_node(format!("n{i}"), pbytes(i));
    }
    let full = core.memory_estimate();
    // 100 nodes each carry a blob + id + overhead — comfortably non-trivial.
    assert!(full > 100 * 64, "estimate {full} too small for 100 nodes");

    // Adding edges raises the estimate.
    for i in 1..100usize {
        core.add_edge(format!("n{}", i - 1), format!("n{i}"), pbytes(i))
            .unwrap();
    }
    let with_edges = core.memory_estimate();
    assert!(
        with_edges > full,
        "edges should raise the estimate: {with_edges} !> {full}"
    );

    // Evicting half the nodes shrinks it.
    let half: Vec<String> = (0..50usize).map(|i| format!("n{i}")).collect();
    core.evict_resident_nodes(&half);
    let evicted = core.memory_estimate();
    assert!(
        evicted < with_edges,
        "eviction should shrink the estimate: {evicted} !< {with_edges}"
    );

    // Hibernation (drop all RAM) returns to ~0.
    core.hibernate();
    assert_eq!(core.memory_estimate(), 0, "hibernated graph estimates 0");
}

#[test]
fn authoritative_materialized_version_is_a_one_shot_publication() {
    let core = GraphCore::new();
    core.add_node("recovered".to_string(), pbytes(1));
    assert_eq!(core.version(), 0, "row replay is not a new mutation");

    core.adopt_materialized_version(7).unwrap();
    assert_eq!(core.version(), 7);
    assert!(
        core.adopt_materialized_version(8).is_err(),
        "a live projection cannot be rewound or advanced by recovery plumbing"
    );
    assert_eq!(core.version(), 7);
}
