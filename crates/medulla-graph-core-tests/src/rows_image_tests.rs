//! The image of a few rows and the notes of rows out of memory (MEDULLA-DURABLE-KERNEL-R064.4).

use medulla_graph_core::graph::{GraphCore, RowsImageRefusal};

fn core() -> GraphCore {
    let core = GraphCore::new();
    for id in ["a", "b", "c"] {
        core.add_node(id.to_string(), id.as_bytes().to_vec());
    }
    for (source, target, blob) in [("a", "b", 1), ("a", "b", 2), ("a", "c", 3), ("b", "b", 4)] {
        core.add_edge(source.to_string(), target.to_string(), vec![blob])
            .unwrap();
    }
    core.mark_dirty();
    core
}

/// MEDULLA-DURABLE-KERNEL-R064.4: the image holds the named rows as the graph holds them.
#[test]
fn an_image_holds_the_named_rows_and_the_edges_between_them() {
    let core = core();
    let (image, version) = core.rows_image(["b", "a", "absent"], 1).unwrap();
    assert_eq!(version, core.version());
    let nodes: Vec<_> = image.nodes.iter().map(|(id, _)| id.as_str()).collect();
    assert_eq!(nodes, ["a", "b"]);
    let edges: Vec<_> = image
        .edges
        .iter()
        .map(|(source, target, blob)| (source.as_str(), target.as_str(), blob[0]))
        .collect();
    assert_eq!(edges, [("a", "b", 1), ("a", "b", 2), ("b", "b", 4)]);
    assert_eq!(image.ledger.len(), core.ledger_len());
    assert_eq!(core.whole_copies(), 0);
}

/// MEDULLA-DURABLE-KERNEL-R064.4: with rows out of memory an absent row says nothing, so
/// there is no image until the graph is loaded whole again.
#[test]
fn a_graph_with_evicted_rows_gives_no_image() {
    let core = core();
    let whole = core.snapshot();
    core.evict_resident_nodes(&["c".to_string()]);
    let refused = |core: &GraphCore| core.rows_image(["a"], 1).err();
    assert_eq!(refused(&core), Some(RowsImageRefusal::Evicted));
    // A replaced image can be a copy of the graph without its evicted rows.
    core.replace_snapshot(core.snapshot()).unwrap();
    assert_eq!(refused(&core), Some(RowsImageRefusal::Evicted));
    let noted = core.clear_noting();
    core.replace_snapshot(whole.clone()).unwrap();
    core.note_reload(noted);
    assert_eq!(refused(&core), None);
    // An eviction during a refill outlives it.
    let noted = core.clear_noting();
    core.replace_snapshot(whole.clone()).unwrap();
    core.evict_resident_nodes(&["a".to_string()]);
    core.note_reload(noted);
    assert_eq!(refused(&core), Some(RowsImageRefusal::Evicted));
    let noted = core.clear_noting();
    core.replace_snapshot(whole).unwrap();
    core.note_reload(noted);
    assert_eq!(
        core.rows_image(["a"], usize::MAX).err(),
        Some(RowsImageRefusal::LedgerFull)
    );
}

/// MEDULLA-DURABLE-KERNEL-R064.4: a copy made while a row was out of memory lacks it. Installed
/// after the refill it must not count as complete.
#[test]
fn a_copy_without_an_evicted_row_leaves_the_graph_incomplete_after_a_refill() {
    let core = core();
    let (whole, complete) = core.snapshot_to_install();
    assert!(complete);
    let noted = core.clear_noting();
    let (copy, complete) = core.snapshot_to_install();
    assert!(!complete);
    core.replace_snapshot(whole).unwrap();
    core.note_reload(noted);
    assert!(core.rows_image(["a"], 1).is_ok());
    core.note_eviction();
    core.replace_snapshot(copy).unwrap();
    assert_eq!(
        core.rows_image(["a"], 1).err(),
        Some(RowsImageRefusal::Evicted)
    );
}
