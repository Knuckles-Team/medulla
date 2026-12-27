//! EH-384, backend level: the scrub cursor is durable. A step that stops
//! mid-graph resumes there after the backend is closed and reopened, the
//! resumed walk skips nothing, and the next cycle finds the same unreadable
//! graph again.

use super::*;
use medulla_protocol_types::protocol::Method;
use medulla_server_api::api::persistence::PersistenceBackend;
use medulla_store::redb_store::NodeUnreadable;
use medulla_store::redb_store::UnsealFailure;
use medulla_store_apply::redb_store::scrub::ScrubBudget;
use medulla_store_apply::redb_store::scrub::ScrubCursor;

const GRAPH: &str = "scrub_backend_graph";
/// A graph whose blocks were sealed under a key that is lost.
const LOST: &str = "a_lost_graph";

fn node(id: &str) -> Method {
    Method::AddNode {
        node_id: id.to_string(),
        properties_msgpack: payload(id),
    }
}

fn payload(id: &str) -> Vec<u8> {
    rmp_serde::to_vec_named(&serde_json::json!({ "id": id })).expect("encode node")
}

/// Store every row under a data key that the backend does not hold.
#[cfg(feature = "security")]
fn plant_unreadable_graph(backend: &RedbBackend) {
    let cipher = medulla_kernel::crypto::ValueCipher::from_key_material(b"a-lost-key");
    let shard = backend.shards[0].shard.upgrade().expect("the open shard");
    medulla_store::redb_store::store_read::write_graph_meta(
        &shard,
        LOST,
        LOST,
        medulla_protocol_types_result_contract::support_04::GraphType::Global,
        None,
    )
    .expect("the graph is named");
    medulla_store_apply::redb_store::checkpoint::restore_graph_rows(
        &shard,
        LOST,
        &[("n0".to_string(), payload("n0"))],
        &[],
        &[],
        1,
        medulla_store::redb_store::DurableCrypto::new(Some(&cipher)),
    )
    .expect("the row is stored under its own key");
}

async fn step(backend: &RedbBackend) -> (u64, Vec<NodeUnreadable>, ScrubCursor) {
    let mut passes = backend
        .scrub_step(ScrubBudget { rows: 3 })
        .await
        .expect("scrub step");
    assert_eq!(passes.len(), 1, "one shard under test");
    let pass = passes.remove(0);
    (pass.scanned, pass.findings, pass.next)
}

#[cfg(feature = "security")]
// spec: MEDULLA-DURABLE-KERNEL-R020
// spec: MEDULLA-DURABLE-KERNEL-R069
#[tokio::test(flavor = "multi_thread")]
async fn scrub_cursor_survives_reopen_and_the_walk_skips_nothing() {
    // No key, injected: the test reads and writes no encryption variable of the process.
    let no_key = medulla_kernel::crypto::AtRestConfig::unencrypted();
    let dir = std::env::temp_dir().join(format!("medulla-scrub-backend-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let dir_s = dir.to_string_lossy().to_string();
    let backend =
        RedbBackend::open_with_shards_and_crypto(dir_s.clone(), 64, 1, &no_key).expect("open");
    plant_unreadable_graph(&backend);
    for id in ["n0", "n1", "n2", "n3", "n4"] {
        backend
            .record_durable(GRAPH, &node(id))
            .await
            .expect("a readable payload commits");
    }
    let finding = NodeUnreadable::new(LOST, "", UnsealFailure::SealedWithoutKey);

    let (scanned, findings, cursor) = step(&backend).await;
    assert_eq!((scanned, findings), (3, vec![finding.clone()]));
    assert_eq!(cursor.graph.as_deref(), Some(GRAPH));
    assert_eq!(cursor.after.as_deref(), Some("n2"));
    backend.shutdown();
    drop(backend);

    let reopened = RedbBackend::open_with_shards_and_crypto(dir_s, 64, 1, &no_key).expect("reopen");
    let (scanned, findings, cursor) = step(&reopened).await;
    assert_eq!(
        (scanned, findings.len()),
        (2, 0),
        "resumed after n2: n3, n4"
    );
    assert_eq!((cursor.graph, cursor.cycles), (None, 1));
    let (scanned, findings, _) = step(&reopened).await;
    assert_eq!(
        (scanned, findings),
        (3, vec![finding]),
        "the next cycle finds it again"
    );
    reopened.shutdown();
    drop(reopened);
    let _ = std::fs::remove_dir_all(&dir);
}

/// A value that a write replaced ends with the walk of its graph: the scrub brings the waiting
/// changes into the blocks (MEDULLA-FEDERATED-QUERY-R768.7).
// spec: MEDULLA-FEDERATED-QUERY-R768.7
#[tokio::test(flavor = "multi_thread")]
async fn a_replaced_value_ends_with_the_scrub_of_its_graph() {
    let no_key = medulla_kernel::crypto::AtRestConfig::unencrypted();
    let dir = tempfile::tempdir().expect("a folder");
    let path = dir.path().to_string_lossy().to_string();
    let backend = RedbBackend::open_with_shards_and_crypto(path, 64, 1, &no_key).expect("open");
    for value in ["value-before", "value-after"] {
        let add = Method::AddNode {
            node_id: "n0".to_string(),
            properties_msgpack: payload(value),
        };
        backend.record_durable(GRAPH, &add).await.expect("stored");
    }
    let plain = medulla_store::redb_store::DurableCrypto::none();
    let waiting = || {
        let shard = backend.shards[0].shard.upgrade().expect("the open shard");
        medulla_store_apply::redb_store::scrub::graphs_to_fold(&shard, plain).expect("listed")
    };
    assert_eq!(waiting(), [GRAPH]);
    step(&backend).await;
    assert!(waiting().is_empty());
    let version = || backend.read_mutation_graph_version(GRAPH);
    let before = version().await.expect("the version");
    backend.rebuild_graph(GRAPH).await.expect("built anew");
    let after = version().await.expect("the version");
    assert_eq!(after, before.map(|version| version + 1));
    let unknown = backend.rebuild_graph("no-such-graph").await;
    assert!(unknown
        .expect_err("refused")
        .starts_with("GRAPH_NOT_FOUND:"));
    backend.shutdown();
}
