//! A graph takes over a whole new image of its rows while others read and write it.

use std::collections::BTreeSet;
use std::future::Future;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Weak};
use std::task::{Context, Poll, Waker};

use medulla_graph_core::graph::GraphCore;
use medulla_semantic_index::unreadable::{at_present, carry, read_anew, Watched};

const ROWS: usize = 2_000;

fn row(value: usize) -> Vec<u8> {
    rmp_serde::to_vec_named(&serde_json::json!({"type": "Code", "value": value})).unwrap()
}

/// A graph whose rows, edges and vector all say `value`.
fn graph(value: usize) -> GraphCore {
    let core = GraphCore::new();
    for at in 0..ROWS {
        core.add_node(format!("n{at}"), row(value));
    }
    core.add_node(format!("only-{value}"), row(value));
    for at in 1..ROWS {
        let ends = (format!("n{}", at - 1), format!("n{at}"));
        core.add_edge(ends.0, ends.1, row(value)).unwrap();
    }
    let vector = vec![value as f32, 1.0];
    let mut vectors = core.semantic_store.write();
    vectors.add_embedding("n0".into(), vector).unwrap();
    drop(vectors);
    core
}

fn finish<T>(request: Watched<impl Future<Output = T>>) -> T {
    let mut request = std::pin::pin!(request);
    let polled = request
        .as_mut()
        .poll(&mut Context::from_waker(Waker::noop()));
    match polled {
        Poll::Ready((answer, refused)) => {
            assert!(!refused);
            answer
        }
        Poll::Pending => panic!("the request waits for nothing"),
    }
}

// spec: MEDULLA-DURABLE-KERNEL-R064.10
#[test]
fn a_reader_has_the_old_rows_or_the_new_ones_while_a_graph_takes_over_an_image() {
    let images = [graph(0).snapshot(), graph(1).snapshot()];
    let core = graph(0);
    let done = AtomicBool::new(false);
    std::thread::scope(|scope| {
        scope.spawn(|| {
            for round in 1..=60 {
                core.replace_snapshot(images[round % 2].clone()).unwrap();
            }
            done.store(true, Ordering::Release);
        });
        for start in 0..3 {
            let (core, done) = (&core, &done);
            scope.spawn(move || {
                let mut at = start;
                while !done.load(Ordering::Acquire) {
                    at = (at + 7) % ROWS;
                    let id = format!("n{at}");
                    assert!(core.has_node(&id), "{id} is there");
                    assert!(core.get_node_properties(&id).is_some(), "{id} has a row");
                    if at > 0 {
                        let before = format!("n{}", at - 1);
                        let edges = core.get_edge_properties(&before, &id);
                        assert_eq!(edges.len(), 1, "{id} has its edge");
                    }
                    assert_eq!(core.node_count(), ROWS + 1);
                }
            });
            scope.spawn(move || {
                while !done.load(Ordering::Acquire) {
                    let view = core.analysis_snapshot();
                    let rows: BTreeSet<_> = view.node_properties.values().collect();
                    assert_eq!(rows.len(), 1, "rows of two images");
                    let edges: BTreeSet<_> = view.edge_properties.values().flatten().collect();
                    assert_eq!(edges, rows, "edges of another image");
                    assert_eq!(view.node_map.len(), ROWS + 1);
                    let copy = core.snapshot();
                    let vector = copy.semantic_store.get_embedding("n0").unwrap();
                    let value = vector[0] as usize;
                    assert!(copy.nodes.iter().all(|(_, blob)| **blob == row(value)));
                    assert_eq!(core.get_nodes_by_label("Code", 0).len(), ROWS + 1);
                }
            });
        }
    });
}

// spec: MEDULLA-DURABLE-KERNEL-R064.10
#[test]
fn a_request_reads_one_image_to_its_end_and_the_next_one_reads_the_new() {
    let core = graph(0);
    core.serve();
    let (was, is) = (row(0), row(1));
    let install = |value: usize| {
        let since = core.writes_seen();
        let next = graph(value).snapshot();
        assert!(core
            .install_read_snapshot(next, 100 + value as u64, &since)
            .unwrap());
    };
    let reads = |value: &Vec<u8>| {
        assert_eq!(core.get_node_properties("n5").as_ref(), Some(value));
        assert_eq!(core.get_edge_properties("n4", "n5"), [value.clone()]);
        let labelled = core.get_nodes_by_label("Code", 0);
        assert!(labelled.iter().all(|(_, blob)| blob == value));
        let view = core.analysis_snapshot();
        assert!(view.node_properties.values().all(|blob| **blob == *value));
    };
    let mut old: Weak<Vec<u8>> = Weak::new();
    finish(
        Watched::new(async {
            // The request read nothing yet. What counts is the image at its begin.
            old = Arc::downgrade(&core.image().node_properties.get("n5").unwrap());
            let (version, vector) = (core.version(), core.semantic_store.read().generation());
            install(1);
            reads(&was);
            assert!(core.is_superseded());
            assert_eq!(core.version(), version);
            assert_eq!(core.semantic_store.read().generation(), vector);
            assert!(core.has_node("only-0") && !core.has_node("only-1"));
            // Work of the request on another thread reads the same.
            std::thread::scope(|scope| {
                scope.spawn(carry(|| reads(&was)));
                // Another request of now has the new rows, and so has a look at the present.
                scope.spawn(|| finish(Watched::new(async { reads(&is) }).on_reading()));
            });
            at_present(|| reads(&is));
            // A second image changes nothing for it.
            install(2);
            reads(&was);
            assert!(old.upgrade().is_some());
            // Who waits for a change reads what came.
            read_anew();
            reads(&row(2));
        })
        .on_reading(),
    );
    reads(&row(2));
    assert!(old.upgrade().is_none(), "nobody holds the old rows");
    // A request that may write works on the present rows from its first to its last.
    finish(Watched::new(async {
        install(1);
        reads(&is);
    }));
}

// spec: MEDULLA-DURABLE-KERNEL-R064.10
#[test]
fn a_write_during_an_install_is_in_the_graph_once() {
    const WRITERS: usize = 3;
    const EACH: usize = 400;
    let core = GraphCore::new();
    core.add_node("root".into(), row(0));
    core.mark_dirty();
    core.serve();
    let (writing, shown) = (AtomicUsize::new(WRITERS), AtomicUsize::new(0));
    let (mut installed, mut again) = (0, 0);
    std::thread::scope(|scope| {
        for writer in 0..WRITERS {
            let (core, writing, shown) = (&core, &writing, &shown);
            scope.spawn(move || {
                for at in 0..EACH {
                    let id = format!("w{writer}-{at}");
                    let mut txn = core.txn();
                    txn.add_node(id.clone(), row(at));
                    txn.add_edge("root".into(), id.clone(), row(at)).unwrap();
                    drop(txn);
                    core.mark_dirty();
                    let mut vectors = core.semantic_store.write();
                    vectors.add_embedding(id, vec![1.0, at as f32]).unwrap();
                    drop(vectors);
                    // Go on when an install came through, so that writes and installs alternate.
                    if at % 40 == 0 {
                        let before = shown.load(Ordering::Acquire);
                        while shown.load(Ordering::Acquire) == before {
                            std::thread::yield_now();
                        }
                    }
                }
                writing.fetch_sub(1, Ordering::AcqRel);
            });
        }
        // The stored rows are the rows of the graph as a copy has them.
        while writing.load(Ordering::Acquire) > 0 || installed == 0 {
            let since = core.writes_seen();
            let (stored, version) = (core.snapshot(), core.version());
            match core.install_read_snapshot(stored, version, &since).unwrap() {
                true => {
                    installed += 1;
                    shown.store(installed, Ordering::Release);
                }
                false => again += 1,
            }
        }
    });
    assert!(
        installed > 5 && again > 5,
        "{installed} installed, {again} again"
    );
    assert_eq!(core.node_count(), 1 + WRITERS * EACH);
    assert_eq!(core.edge_count(), WRITERS * EACH);
    assert_eq!(core.version(), (1 + WRITERS * EACH) as u64);
    let vectors = core.semantic_store.read();
    for writer in 0..WRITERS {
        for at in 0..EACH {
            let id = format!("w{writer}-{at}");
            assert_eq!(core.get_node_properties(&id), Some(row(at)), "{id}");
            assert_eq!(core.get_edge_properties("root", &id).len(), 1, "{id}");
            assert!(vectors.get_embedding(&id).is_some(), "{id}");
        }
    }
}

// spec: MEDULLA-DURABLE-KERNEL-R064.10
#[test]
fn rows_that_did_not_change_are_there_once_while_two_images_are() {
    let core = graph(0);
    let held = Arc::clone(&core.image().node_properties.get("n5").unwrap());
    let since = core.writes_seen();
    let next = graph(0);
    next.add_node("n6".into(), row(9));
    assert!(core.install_loaded_core(next, 7, &since));
    assert!(Arc::ptr_eq(
        &held,
        &core.image().node_properties.get("n5").unwrap()
    ));
    assert_eq!(core.get_node_properties("n6"), Some(row(9)));
    assert_eq!(core.version(), 7);
}
