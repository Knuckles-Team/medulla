//! EH-384 scrub tests, storage level: a graph whose blocks do not open is found
//! and named, a bounded walk skips nothing, and the cursor resumes.

use super::*;
use crate::redb_store::dump::{read_graph_dump, read_graph_dump_page, PageCursorRef};
use crate::redb_store::store_control::commit_ops;
use medulla_protocol_types::protocol::Method;
use medulla_store::redb_store::store_read::read_one_node;
use medulla_store::redb_store::temp_path;
use medulla_store::redb_store::UnsealFailure;

pub const GRAPH: &str = "scrub_graph";
const NODE_IDS: [&str; 5] = ["n0", "n1", "n2", "n3", "n4"];
/// A graph before `GRAPH` in the walk, stored under a key that no reader of the test holds.
#[cfg(feature = "security")]
const LOST: &str = "a_lost_graph";

/// A blob with sealed framing (magic byte + nonce room) in a deployment with
/// no data key: exactly what an at-rest-encrypted row looks like after its
/// key is lost. No write of such a store stores it, and every reader refuses it.
fn sealed_without_key() -> Vec<u8> {
    let mut blob = vec![0xE6];
    blob.extend_from_slice(&[0u8; 40]);
    blob
}

fn payload(id: &str) -> Vec<u8> {
    rmp_serde::to_vec_named(&serde_json::json!({ "id": id })).expect("encode node")
}

/// A shard holding `GRAPH` with five nodes, and `LOST`, of which no block opens.
#[cfg(feature = "security")]
fn planted_shard(tag: &str) -> (Shard, std::path::PathBuf) {
    let path = temp_path("medulla-scrub", tag);
    let shard = Shard::open(&path).expect("open scrub shard");
    plant_lost_graph(&shard);
    let nodes = NODE_IDS.map(|id| (id, payload(id)));
    commit_nodes(&shard, &nodes, &format!("scrub-plant-{tag}"));
    (shard, path)
}

#[cfg(feature = "security")]
fn plant_lost_graph(shard: &Shard) {
    use medulla_protocol_types_result_contract::support_04::GraphType;
    let cipher = medulla_kernel::crypto::ValueCipher::from_key_material(b"a-lost-key");
    medulla_store::redb_store::store_read::write_graph_meta(
        shard,
        LOST,
        LOST,
        GraphType::Global,
        None,
    )
    .expect("the graph is named");
    crate::redb_store::checkpoint::restore_graph_rows(
        shard,
        LOST,
        &[("n0".to_string(), payload("n0"))],
        &[],
        &[],
        1,
        DurableCrypto::new(Some(&cipher)),
    )
    .expect("the row is stored under its own key");
}

/// The rows of a sealed graph are opened on several threads. The pages give the rows and the order
/// of the whole dump, whatever the size of a page, and under another key the graph is refused.
// spec: MEDULLA-TYPED-PACKS-R106.34
#[cfg(feature = "security")]
#[test]
fn the_pages_of_a_sealed_graph_are_its_dump() {
    const ROWS: usize = 1_500;
    let path = temp_path("medulla-scrub", "pages");
    let shard = Shard::open(&path).expect("open shard");
    let own = medulla_kernel::crypto::ValueCipher::from_key_material(b"own-key");
    let other = medulla_kernel::crypto::ValueCipher::from_key_material(b"other-key");
    let id = |n: usize| format!("n{n:04}");
    let nodes: Vec<_> = (0..ROWS).map(|n| (id(n), payload(&id(n)))).collect();
    let edges: Vec<_> = (0..ROWS)
        .map(|n| (id(n), id(ROWS - 1 - n), payload(&format!("e{n}"))))
        .collect();
    // The first commit names the graph in the catalog of the file; its row is replaced below.
    commit_nodes(&shard, &[(&id(0), payload(&id(0)))], "sealed-pages");
    crate::redb_store::checkpoint::restore_graph_rows(
        &shard,
        GRAPH,
        &nodes,
        &edges,
        &[],
        2,
        DurableCrypto::new(Some(&own)),
    )
    .expect("the graph is stored");

    let whole = read_graph_dump(&shard, GRAPH, DurableCrypto::new(Some(&own)))
        .expect("the graph is read")
        .expect("the graph exists");
    assert_eq!((whole.nodes.len(), whole.edges.len()), (ROWS, ROWS));
    for page_size in [257, ROWS - 1, 4_096] {
        let (mut nodes, mut edges) = (Vec::new(), Vec::new());
        let mut after: (Option<String>, Option<(String, String, u32)>) = (None, None);
        loop {
            let cursor = PageCursorRef {
                node_offset: 0,
                edge_offset: 0,
                node_after: after.0.as_deref(),
                edge_after: after
                    .1
                    .as_ref()
                    .map(|(source, target, at)| (source.as_str(), target.as_str(), *at)),
                page_size,
            };
            let page = read_graph_dump_page(&shard, GRAPH, DurableCrypto::new(Some(&own)), cursor)
                .expect("the page is read")
                .expect("the graph exists");
            nodes.extend(page.nodes);
            edges.extend(page.edges);
            after = (page.node_after, page.edge_after);
            if page.nodes_exhausted && page.edges_exhausted {
                break;
            }
        }
        assert_eq!(nodes, whole.nodes, "{page_size}");
        assert_eq!(edges, whole.edges, "{page_size}");
    }

    let cursor = PageCursorRef {
        node_offset: 0,
        edge_offset: 0,
        node_after: None,
        edge_after: None,
        page_size: ROWS,
    };
    let refused = read_graph_dump_page(&shard, GRAPH, DurableCrypto::new(Some(&other)), cursor)
        .err()
        .expect("no row opens under another key");
    assert!(refused.starts_with("STORED_ROW_UNREADABLE:"), "{refused}");
    drop(shard);
    let _ = std::fs::remove_file(&path);
}

/// Commit `nodes` to `GRAPH` in a store without a data key.
fn commit_nodes(shard: &Shard, nodes: &[(&str, Vec<u8>)], drain_id: &str) {
    let mut ops: Vec<(String, Method)> = nodes
        .iter()
        .map(|(id, properties)| {
            let method = Method::AddNode {
                node_id: (*id).to_string(),
                properties_msgpack: properties.clone(),
            };
            (GRAPH.to_string(), method)
        })
        .collect();
    commit_ops(
        shard,
        crate::redb_store::store_control::DrainInput {
            ops: &mut ops,
            raft_log_ops: &mut Vec::new(),
            write_counts: &mut Vec::new(),
            drain_id,
            committed_at_ms: 1,
        },
        DurableCrypto::none(),
        #[cfg(feature = "security")]
        &mut medulla_store::redb_store::AuditTailCache::new(),
    )
    .expect("every payload is one the store opens again");
}

/// A served media row is sealed by the media runtime. A store without a data key gives it back as
/// it was written, on every read, and a later write may replace it.
// spec: MEDULLA-UNIFIED-DATA-PLANE-R798.1
#[cfg(feature = "security")]
#[test]
fn a_media_row_of_a_store_without_a_data_key_is_read_as_written() {
    let path = temp_path("medulla-scrub", "media");
    let shard = Shard::open(&path).expect("open shard");
    let media = format!(
        "{}document_{}",
        medulla_kernel::crypto::SERVED_MODALITY_ROW_PREFIX,
        "a".repeat(64)
    );
    let nodes = [("n0", payload("n0")), (&media, sealed_without_key())];
    commit_nodes(&shard, &nodes, "media-first");
    commit_nodes(&shard, &nodes[1..], "media-again");
    let mut expected = nodes.map(|(id, bytes)| (id.to_string(), bytes)).to_vec();
    expected.sort();

    let plain = DurableCrypto::none();
    let dump = read_graph_dump(&shard, GRAPH, plain)
        .expect("the graph is read")
        .expect("the graph exists");
    assert_eq!(dump.nodes, expected);
    let page = read_graph_dump_page(
        &shard,
        GRAPH,
        plain,
        PageCursorRef {
            node_offset: 0,
            edge_offset: 0,
            node_after: None,
            edge_after: None,
            page_size: 10,
        },
    )
    .expect("the page is read")
    .expect("the graph exists");
    assert_eq!(page.nodes, expected);
    let one = read_one_node(&shard, GRAPH, &media, plain).expect("the row is read");
    assert_eq!(one, Some(sealed_without_key()));
    let budget = ScrubBudget { rows: 100 };
    let pass = scrub_pass(&shard, plain, &ScrubCursor::default(), budget).expect("scrub pass");
    assert_eq!(pass.findings, vec![]);
    drop(shard);
    let _ = std::fs::remove_file(&path);
}

#[cfg(feature = "security")]
fn expected_finding() -> NodeUnreadable {
    NodeUnreadable::new(LOST, "", UnsealFailure::SealedWithoutKey)
}

#[cfg(feature = "security")]
#[test]
fn one_pass_finds_and_names_the_unreadable_graph() {
    let (shard, path) = planted_shard("one-pass");
    let pass = scrub_pass(
        &shard,
        DurableCrypto::none(),
        &ScrubCursor::default(),
        ScrubBudget { rows: 100 },
    )
    .expect("scrub pass");
    assert_eq!(pass.scanned, NODE_IDS.len() as u64, "every row opened");
    assert_eq!(pass.findings, vec![expected_finding()]);
    assert_eq!(
        pass.next,
        ScrubCursor {
            graph: None,
            after: None,
            cycles: 1
        }
    );
    let read = read_one_node(&shard, LOST, "n0", DurableCrypto::none())
        .expect_err("a point read of the unreadable row fails closed");
    assert!(read.starts_with("NODE_UNREADABLE:"), "{read}");
    drop(shard);
    let _ = std::fs::remove_file(&path);
}

#[cfg(feature = "security")]
#[test]
fn bounded_passes_resume_from_the_cursor_and_skip_nothing() {
    let (shard, path) = planted_shard("bounded");
    let budget = ScrubBudget { rows: 2 };
    let mut cursor = ScrubCursor::default();
    let mut scanned = Vec::new();
    let mut findings = Vec::new();
    for _ in 0..3 {
        let pass = scrub_pass(&shard, DurableCrypto::none(), &cursor, budget).expect("pass");
        assert!(pass.scanned <= 2, "a pass stays inside its budget");
        scanned.push(pass.scanned);
        findings.extend(pass.findings);
        cursor = pass.next;
    }
    assert_eq!(scanned, vec![2, 2, 1]);
    assert_eq!(findings, vec![expected_finding()]);
    assert_eq!(cursor.cycles, 1, "three bounded passes complete one cycle");
    assert_eq!(cursor.graph, None);
    drop(shard);
    let _ = std::fs::remove_file(&path);
}

#[test]
fn an_empty_store_completes_a_cycle_with_nothing_scanned() {
    let path = temp_path("medulla-scrub", "empty");
    let shard = Shard::open(&path).expect("open scrub shard");
    let pass = scrub_pass(
        &shard,
        DurableCrypto::none(),
        &ScrubCursor::default(),
        ScrubBudget { rows: 8 },
    )
    .expect("scrub pass");
    assert_eq!((pass.scanned, pass.findings.len()), (0, 0));
    assert_eq!(pass.next.cycles, 1);
    assert_eq!(
        load_scrub_cursor(&shard).expect("cursor"),
        ScrubCursor::default()
    );
    drop(shard);
    let _ = std::fs::remove_file(&path);
}

/// One maintenance write of `GRAPH`.
fn in_write(
    shard: &Shard,
    id: &str,
    run: impl FnOnce(&ShardWrite<'_>) -> Result<(), String>,
) -> Result<(), String> {
    let members = shard.graph_members(&[GRAPH])?;
    let (group, batches) = shard.admit_maintenance(&members, id)?;
    let done = (|| {
        let write = ShardWrite::open(shard, &group, &members, &batches)?;
        run(&write)?;
        write.finish()
    })();
    match done {
        Ok(()) => shard.commit_drain(group, &batches, 1),
        Err(error) => shard.mutations().abort_group(group).and(Err(error)),
    }
}

/// Whichever block of a graph is lost, the graph is built again from its rows, or the repair is
/// refused because a name, a row or an edge is lost itself.
// spec: MEDULLA-FEDERATED-QUERY-R768.7
#[test]
fn a_graph_that_lost_a_block_is_built_again_from_its_rows() {
    use medulla_storage_recovery::shard_tables::GRAPH_BLOCKS;
    const ROWS: usize = 600;
    let plain = DurableCrypto::none();
    let row = |n: usize| (format!("n{n:03}"), payload(&format!("text {n}")));
    let nodes: Vec<_> = (0..ROWS).map(row).collect();
    let edges: Vec<_> = (1..ROWS)
        .map(|n| (row(n).0, row(n / 2).0, payload("edge")))
        .collect();
    let (mut repaired, mut refused) = (0, 0);
    for lost in 0.. {
        let path = temp_path("medulla-scrub", &format!("lost-{lost}"));
        let shard = Shard::open(&path).expect("open shard");
        crate::redb_store::checkpoint::restore_graph_rows(
            &shard,
            GRAPH,
            &nodes,
            &edges,
            &[],
            1,
            plain,
        )
        .expect("the graph is stored");
        medulla_store::redb_store::store_read::write_graph_meta(
            &shard,
            GRAPH,
            GRAPH,
            medulla_protocol_types_result_contract::support_04::GraphType::Global,
            None,
        )
        .expect("the graph is named");
        let rows = || {
            let dump = read_graph_dump(&shard, GRAPH, plain).expect("read");
            dump.map(|dump| (dump.nodes, dump.edges))
        };
        let whole = rows();
        in_write(&shard, "fold", |write| fold(write, GRAPH, plain)).expect("folded");
        let handle = shard.graph(GRAPH).expect("the graph");
        let block = {
            let read = shard.read(&handle).expect("read");
            let blocks = read.scoped_owner_table(GRAPH_BLOCKS).expect("blocks");
            let mut ids = blocks.scope_rows().expect("rows");
            ids.nth(lost)
                .map(|found| found.expect("a block").0.value().1)
        };
        let Some(block) = block else { break };
        in_write(&shard, "lose", |write| {
            let mut blocks = write.graph(GRAPH)?.open_scoped_table(GRAPH_BLOCKS)?;
            blocks.remove((GRAPH, block))
        })
        .expect("the block is lost");
        match in_write(&shard, "rebuild", |write| {
            rebuild(&shard, write, GRAPH, plain)
        }) {
            Ok(()) => {
                repaired += 1;
                assert_eq!(rows(), whole);
                in_write(&shard, "erase", |write| {
                    let (rows, _) = write.graph(GRAPH)?.rows(plain)?;
                    nodes.iter().try_for_each(|(id, _)| rows.remove(id))
                })
                .expect("every order of the entries is there");
            }
            Err(error) => {
                refused += 1;
                let named = ["STORED_ROW_UNREADABLE:", "NODE_UNREADABLE:"];
                assert!(named.iter().any(|code| error.starts_with(code)), "{error}");
            }
        }
        drop(shard);
        let _ = std::fs::remove_file(&path);
    }
    assert!(repaired > 2 && refused > 0, "{repaired} {refused}");
}
