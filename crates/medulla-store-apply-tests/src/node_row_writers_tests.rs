//! Every way a node row gets into a store (MEDULLA-IDENTITY-R760.24).
//!
//! A generic write, however it was sent, is applied by `apply_method_rows_ref`, which judges it
//! against the rows of the open transaction. This list names every other place that inserts a
//! node row, and why it needs no such judgement. A new one makes the test red.

use std::path::{Path, PathBuf};

/// The crates that may open the table of the nodes, by the start of their names.
const STORES: [&str; 8] = [
    "medulla-store/",
    "medulla-store-apply/",
    "medulla-work-store/",
    "medulla-lane-store/",
    "medulla-resource-store/",
    "medulla-persistence",
    "medulla-storage/",
    "medulla-transaction/",
];

/// The files that insert a node row, and how often.
const WRITERS: &[(&str, usize)] = &[
    // The one applier of generic writes, and the two row helpers only it calls.
    ("medulla-store-apply/src/redb_store/method_rows.rs", 2),
    ("medulla-store/src/redb_store/store_rows.rs", 2),
    // The operations on work items write their own rows, and judge the receipts of a worker.
    ("medulla-store/src/redb_store/store_read.rs", 1),
    ("medulla-work-store/src/redb_store/work_item/commit.rs", 1),
    (
        "medulla-work-store/src/redb_store/work_item/conversation.rs",
        2,
    ),
    (
        "medulla-work-store/src/redb_store/work_item/sealed_record.rs",
        1,
    ),
    // The reference to a blob: one reserved key on a stored row, never on a work item.
    ("medulla-store-apply/src/redb_store/crossmodal.rs", 1),
    // Rows that were judged when they were first written: a checkpoint, the replay of a published
    // image, and the graph whose orders are built anew from the same rows.
    ("medulla-store-apply/src/redb_store/checkpoint.rs", 2),
    ("medulla-store-apply/src/redb_store/scrub.rs", 1),
    ("medulla-store-apply/src/redb_store/store_state.rs", 1),
];

/// The files that open the tables of the rows themselves: the one that writes rows, and the move
/// of a graph between shards by an operator.
const TABLES: [&str; 2] = [
    "medulla-persistence-shardops/src/online_reshard/stored_rows.rs",
    "medulla-store/src/redb_store/segments.rs",
];

fn sources(directory: &Path, found: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(directory).unwrap() {
        let path = entry.unwrap().path();
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        if name.contains("test") || name == "target" {
            continue;
        }
        if path.is_dir() {
            sources(&path, found);
        } else if name.ends_with(".rs") {
            found.push(path);
        }
    }
}

/// The code of a file without comments, white space and its tests.
fn code(file: &Path) -> String {
    let text = std::fs::read_to_string(file).unwrap();
    let served = text.split("#[cfg(test)]\nmod ").next().unwrap_or_default();
    served
        .lines()
        .filter(|line| !line.trim_start().starts_with("//"))
        .flat_map(str::split_whitespace)
        .collect()
}

// spec: MEDULLA-IDENTITY-R760.24
#[test]
fn no_other_place_inserts_a_node_row() {
    let crates = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let mut files = Vec::new();
    sources(crates, &mut files);
    let (mut found, mut tables) = (Vec::new(), Vec::new());
    for file in &files {
        let name = file.strip_prefix(crates).unwrap().to_string_lossy();
        let code = code(file);
        if code.contains("open_scoped_table(GRAPH_PIECES)") {
            tables.push(name.clone().into_owned());
        }
        if !STORES.iter().any(|store| name.starts_with(store)) {
            assert!(
                !code.contains(".nodes(crypto)") && !code.contains(".rows(crypto)"),
                "{name} opens the rows for a write"
            );
            continue;
        }
        let inserts = code.matches("nodes.insert(").count();
        let inserts = inserts + code.matches("nodes.insert_kept(").count();
        if inserts > 0 {
            found.push((name.into_owned(), inserts));
        }
    }
    let mut expected: Vec<_> = WRITERS
        .iter()
        .map(|(file, inserts)| (file.to_string(), *inserts))
        .collect();
    found.sort();
    expected.sort();
    assert_eq!(found, expected);
    tables.sort();
    assert_eq!(tables, TABLES);
}
