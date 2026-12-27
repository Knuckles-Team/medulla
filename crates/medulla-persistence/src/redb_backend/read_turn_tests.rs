use super::*;
use medulla_protocol_types::protocol::Method;
use medulla_semantic_index::commit_rights::{CommitRights, WORK_UNNAMED};
use medulla_semantic_index::unreadable::Watched;
use medulla_work_store::redb_store::work_item_capability::AuthenticatedAuthority;

const GRAPH: &str = "graph";

fn authority() -> AuthenticatedAuthority {
    AuthenticatedAuthority {
        tenant: "tenant-a".to_string(),
        audience: "audience".to_string(),
        principal: format!("principal:sha256:{}", "a".repeat(64)),
        agent_id: "worker".to_string(),
        session: "session".to_string(),
        authority_epoch: 1,
        incarnation_id: "incarnation".to_string(),
        now_ms: 1,
    }
}

async fn verify(backend: &RedbBackend) -> Result<bool, String> {
    let request = serde_json::json!({
        "schema_version": "1", "work_item_id": "work-item:absent", "capability": [0],
    });
    let request = serde_json::from_value(request).expect("a request");
    let answer = backend.verify_work_item_claim_capability(GRAPH, request, authority());
    answer.await.map(|answer| answer.valid)
}

struct Lost;

impl CommitRights for Lost {
    fn still_stand(&self) -> Result<(), String> {
        Err("WRITE_CONFLICT: lost".to_string())
    }
}

/// Who was admitted to read in the turn of the writer is answered there while its rights stand,
/// and writes nothing.
// spec: MEDULLA-IDENTITY-R760.29
#[tokio::test(flavor = "multi_thread")]
async fn a_read_in_the_turn_of_the_writer_is_answered_and_a_write_of_it_is_refused() {
    let _env_read_lock = medulla_kernel::crypto::acquire_test_env_read_lock().await;
    let dir = tempfile::tempdir().expect("directory");
    let path = dir.path().to_string_lossy().to_string();
    let backend = Arc::new(RedbBackend::open_with_shards(path, 64, 1).expect("open"));

    let (answer, _) = Watched::new(verify(&backend))
        .on_reading_in_turn(None)
        .await;
    assert_eq!(answer, Ok(false));
    let read = Watched::new(verify(&backend)).on_reading_in_turn(Some(Arc::new(Lost)));
    assert_eq!(read.await.0, Err("WRITE_CONFLICT: lost".to_string()));

    let refused = |rights: Option<Arc<dyn CommitRights>>| {
        let backend = Arc::clone(&backend);
        async move {
            let write = async {
                let request = serde_json::json!({
                    "schema_version": "1", "work_item_id": "work-item:absent",
                });
                let request = serde_json::from_value(request).expect("a request");
                let minted = backend.mint_work_item_claim_capability(GRAPH, request, authority());
                minted.await.map(drop)
            };
            Watched::new(write).on_reading_in_turn(rights).await.0
        }
    };
    for rights in [None, Some(Arc::new(Lost) as Arc<dyn CommitRights>)] {
        let reason = refused(rights).await.expect_err("the write is refused");
        assert!(reason.contains(WORK_UNNAMED), "{reason}");
    }
}

/// A graph is loaded beside the writes of others: after its first page a load does not wait for
/// the writer of the shard, and it goes on when that writer is held inside a commit.
// spec: MEDULLA-DURABLE-KERNEL-R873.2
#[tokio::test(flavor = "multi_thread")]
async fn a_later_page_of_a_graph_does_not_wait_for_the_writer() {
    let _env_read_lock = medulla_kernel::crypto::acquire_test_env_read_lock().await;
    let dir = tempfile::tempdir().expect("directory");
    let path = dir.path().to_string_lossy().to_string();
    let written = RedbBackend::open_with_shards(path.clone(), 64, 1).expect("open");
    let kind = medulla_protocol_types_result_contract::support_04::GraphType::Global;
    let named = written.register_graph(GRAPH, GRAPH, kind).await;
    named.expect("the graph");
    for id in ["a", "b", "c"] {
        let row = serde_json::json!({ "type": "Task" });
        let node = Method::AddNode {
            node_id: id.to_string(),
            properties_msgpack: rmp_serde::to_vec_named(&row).expect("a row"),
        };
        written.record_durable(GRAPH, &node).await.expect("a node");
    }
    written.close().expect("closed");
    drop(written);

    let (control, entered, release_tx) = RedbGroupCommitTestControl::new();
    let backend = RedbBackend::open_with_shards_and_config(
        path,
        64,
        1,
        RedbGroupCommitConfig {
            linger: std::time::Duration::from_millis(2),
            shallow_threshold: 32,
            enqueue_timeout: std::time::Duration::from_secs(5),
            test_control: Some(control),
        },
        medulla_storage::StoreOpenOptions::default(),
        &medulla_kernel::crypto::AtRestConfig::from_env().expect("crypto"),
    );
    let backend = Arc::new(backend.expect("open"));
    let mut release = ReleaseOnDrop::new(release_tx);
    let page = |cursor| {
        let backend = Arc::clone(&backend);
        let read = move || backend.read_graph_material_page_blocking(GRAPH, cursor, 2);
        async move {
            let read = tokio::task::spawn_blocking(read);
            let within = tokio::time::timeout(std::time::Duration::from_secs(20), read).await;
            let read = within.expect("the page does not wait").expect("a reader");
            read.expect("a page").expect("the graph")
        }
    };
    let ids = |page: &medulla_core::registry::MaterialPage| {
        page.nodes
            .iter()
            .map(|(id, _)| id.clone())
            .collect::<Vec<_>>()
    };
    let mut first = page(None).await;
    while first.nodes.is_empty() {
        first = page(first.next_cursor).await;
    }
    assert_eq!(ids(&first), ["a", "b"]);

    let (done, answered) = oneshot::channel();
    let held = Cmd::RaftLogAppend {
        group_id: 0,
        entries: vec![(1, vec![1; 32])],
        done,
    };
    backend.shards[0].tx.send(held).expect("the writer lives");
    let is_held = move || {
        medulla_kernel::test_rendezvous::recv_within(&entered, "the writer");
    };
    tokio::task::spawn_blocking(is_held).await.expect("held");
    let second = page(first.next_cursor).await;
    assert_eq!(ids(&second), ["c"]);
    assert_eq!(
        second.source_snapshot_version,
        first.source_snapshot_version
    );

    release.release().expect("the writer is still held");
    answered.await.expect("an answer").expect("durable");
}
