use super::*;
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
                drop(minted.await);
            };
            Watched::new(write).on_reading_in_turn(rights).await;
        }
    };
    for rights in [None, Some(Arc::new(Lost) as Arc<dyn CommitRights>)] {
        // A test ends where the shipped engine refuses.
        let ended = tokio::spawn(refused(rights)).await;
        let reason = ended.expect_err("the write is refused").into_panic();
        let reason = reason.downcast::<String>().expect("a reason");
        assert!(reason.starts_with(WORK_UNNAMED), "{reason}");
    }
}
