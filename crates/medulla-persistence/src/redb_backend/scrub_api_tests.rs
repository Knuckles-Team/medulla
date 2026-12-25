//! EH-384, backend level: the scrub cursor is durable. A step that stops
//! mid-graph resumes there after the backend is closed and reopened, the
//! resumed walk skips nothing, and the next cycle finds the same unreadable
//! row again.

use super::*;
use medulla_protocol_types::protocol::Method;
use medulla_server_api::api::persistence::PersistenceBackend;
use medulla_store::redb_store::NodeUnreadable;
use medulla_store::redb_store::UnsealFailure;
use medulla_store_apply::redb_store::scrub::ScrubBudget;
use medulla_store_apply::redb_store::scrub::ScrubCursor;

const GRAPH: &str = "scrub_backend_graph";
const CORRUPT: &str = "n2";

fn node(id: &str) -> Method {
    Method::AddNode {
        node_id: id.to_string(),
        properties_msgpack: payload(id),
    }
}

fn payload(id: &str) -> Vec<u8> {
    rmp_serde::to_vec_named(&serde_json::json!({ "id": id })).expect("encode node")
}

/// Store the row of `CORRUPT` under a data key that the backend does not hold.
#[cfg(feature = "security")]
fn plant_unreadable_row(backend: &RedbBackend) {
    let cipher = medulla_kernel::crypto::ValueCipher::from_key_material(b"a-lost-key");
    let shard = backend.shards[0].shard.upgrade().expect("the open shard");
    medulla_store_apply::redb_store::checkpoint::restore_graph_rows(
        &shard,
        GRAPH,
        &[(CORRUPT.to_string(), payload(CORRUPT))],
        &[],
        &[],
        (
            1,
            &medulla_storage_recovery::object::fetch::CommitName {
                batch_id: "batch:last".to_string(),
                committed_at_ms: 1,
            },
        ),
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
    plant_unreadable_row(&backend);
    for id in ["n0", "n1", "n3", "n4"] {
        backend
            .record_durable(GRAPH, &node(id))
            .await
            .expect("a readable payload commits");
    }
    let finding = NodeUnreadable::new(GRAPH, CORRUPT, UnsealFailure::SealedWithoutKey);

    let (scanned, findings, cursor) = step(&backend).await;
    assert_eq!((scanned, findings), (3, vec![finding.clone()]));
    assert_eq!(cursor.graph.as_deref(), Some(GRAPH));
    assert_eq!(cursor.after.as_deref(), Some(CORRUPT));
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
